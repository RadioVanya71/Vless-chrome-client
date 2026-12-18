//! Equirectangular, embedded atlas. No tile requests or device geolocation.
use super::*;
use crate::geography::Location;
use egui::{pos2, vec2, Pos2, Rect, Stroke};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

struct Country {
    point: Pos2,
    ru: &'static str,
    en: &'static str,
}

fn country(code: &str) -> Option<&'static Country> {
    countries().get(code)
}

fn countries() -> &'static HashMap<&'static str, Country> {
    static COUNTRIES: OnceLock<HashMap<&str, Country>> = OnceLock::new();
    COUNTRIES.get_or_init(|| {
        include_str!("../../assets/countries.tsv")
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let key = fields.next()?;
                let point = pos2(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
                Some((
                    key,
                    Country {
                        point,
                        ru: fields.next()?,
                        en: fields.next()?,
                    },
                ))
            })
            .collect()
    })
}

fn position(loc: &Location) -> Option<Pos2> {
    if let Some([x, y]) = loc.coordinates {
        return Some(pos2(x as f32 / 1000., y as f32 / 1000.));
    }
    Some(country(&loc.country)?.point)
}

fn caption(loc: &Location, lang: Language) -> String {
    if let (Some(_), Some(city)) = (loc.coordinates, &loc.city) {
        if lang == Language::Russian {
            let name = match city.as_str() {
                "amsterdam" => "Амстердам",
                "tokyo" => "Токио",
                "berlin" => "Берлин",
                "frankfurt am main" | "frankfurt" => "Франкфурт-на-Майне",
                "helsinki" => "Хельсинки",
                "stockholm" => "Стокгольм",
                "london" => "Лондон",
                "paris" => "Париж",
                "warsaw" => "Варшава",
                "new york" | "new york city" => "Нью-Йорк",
                "singapore" => "Сингапур",
                _ => "",
            };
            if !name.is_empty() {
                return name.into();
            }
        }
        return city
            .split_whitespace()
            .map(|word| {
                let mut chars = word.chars();
                chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    country(&loc.country)
        .map(|c| {
            if lang == Language::English {
                c.en
            } else {
                c.ru
            }
        })
        .unwrap_or(&loc.country)
        .to_owned()
}

// Only idle hints may use provider labels. Never treat them as verified exits.
fn hint(server: &model::Server) -> Option<Pos2> {
    if let Some(c) = country(&server.country.to_ascii_uppercase()) {
        return Some(c.point);
    }
    let name = server.label().trim();
    let mut chars = name.chars();
    let flag = |ch: char| {
        ('🇦'..='🇿')
            .contains(&ch)
            .then(|| (ch as u32 - '🇦' as u32) as u8 + b'A')
    };
    let code = if let Some(first) = flag(chars.next()?) {
        String::from_utf8(vec![first, flag(chars.next()?)?]).ok()?
    } else {
        name.split(|ch: char| !ch.is_alphabetic())
            .next()?
            .to_owned()
    };
    if let Some(c) = country(&code) {
        return Some(c.point);
    }
    // Match whole single-word country names in provider labels such as SMART-Германия.
    static NAMES: OnceLock<HashMap<String, Pos2>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        countries()
            .values()
            .flat_map(|c| [c.ru, c.en].map(|name| (name.to_lowercase(), c.point)))
            .collect()
    });
    name.split(|ch: char| !ch.is_alphabetic())
        .filter(|part| part.len() > 2)
        .find_map(|part| names.get(&part.to_lowercase()).copied())
}

fn atlas(ctx: &egui::Context) -> egui::TextureHandle {
    let key = egui::Id::new("world-atlas");
    if let Some(texture) = ctx.data(|d| d.get_temp(key)) {
        return texture;
    }
    static FULL: OnceLock<Arc<egui::ColorImage>> = OnceLock::new();
    static SMALL: OnceLock<Arc<egui::ColorImage>> = OnceLock::new();
    let limit = ctx.input(|i| i.max_texture_side);
    let slot = if limit >= 4096 { &FULL } else { &SMALL };
    let pixels = slot.get_or_init(|| {
        let atlas = image::load_from_memory(include_bytes!("../../assets/world.png"))
            .expect("embedded world atlas");
        let atlas = if limit >= 4096 {
            atlas
        } else {
            atlas.thumbnail(2048, 1024)
        };
        Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            [atlas.width() as usize, atlas.height() as usize],
            atlas.to_rgba8().as_raw(),
        ))
    });
    let texture = ctx.load_texture(
        "world",
        egui::ImageData::Color(pixels.clone()),
        egui::TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR_REPEAT
        },
    );
    ctx.data_mut(|d| d.insert_temp(key, texture.clone()));
    texture
}

#[derive(Clone, Copy)]
struct Camera {
    center: Pos2,
    zoom: f32,
}
const WORLD: Camera = Camera {
    center: pos2(0., 25.),
    zoom: 1.,
};
fn delta(x: f32) -> f32 {
    (x + 180.).rem_euclid(360.) - 180.
}
fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
struct Flight {
    start: Camera,
    target: Option<Pos2>,
    since: f64,
}
impl Flight {
    fn sample(self, time: f64) -> (Camera, bool) {
        let t = ((time - self.since) / 1.15) as f32;
        let end = self
            .target
            .map_or(WORLD, |center| Camera { center, zoom: 8. });
        if t >= 1. {
            return (end, true);
        }
        let dx = delta(end.center.x - self.start.center.x);
        let dy = end.center.y - self.start.center.y;
        let moving = self.start.zoom > 1. && end.zoom > 1.;
        let mid = (8. / (1. + dx.hypot(dy) / 24.)).clamp(1., self.start.zoom);
        let zoom = if moving {
            self.start.zoom
                + (mid - self.start.zoom) * ease(t * 2.7)
                + (end.zoom - mid) * ease((t - 0.58) / 0.42)
        } else {
            self.start.zoom + (end.zoom - self.start.zoom) * ease(t)
        };
        let pan = if moving {
            ease((t - 0.12) / 0.72)
        } else {
            ease(t)
        };
        (
            Camera {
                center: self.start.center + vec2(dx, dy) * pan,
                zoom,
            },
            false,
        )
    }
}

fn camera(ctx: &egui::Context, target: Option<Pos2>) -> (Camera, bool) {
    let now = ctx.input(|i| i.time);
    let key = egui::Id::new("world-camera");
    let (camera, done) = ctx.data_mut(|d| {
        let f = d.get_temp_mut_or_insert_with(key, || Flight {
            start: WORLD,
            target: None,
            since: now - 2.,
        });
        if target != f.target {
            *f = Flight {
                start: f.sample(now).0,
                target,
                since: now,
            };
        }
        f.sample(now)
    });
    if !done {
        ctx.request_repaint();
    }
    (camera, done)
}

fn pin(p: &egui::Painter, at: Pos2, label: &str, small: bool) {
    let green = Color32::from_rgb(50, 243, 176);
    let r = if small { 4. } else { 7. };
    for k in [4.5, 2.7, 1.6] {
        p.circle(
            at,
            r * k,
            green.gamma_multiply(0.09),
            Stroke::new(1_f32, green.gamma_multiply(0.7 / k)),
        );
    }
    p.circle(at, r, green, Stroke::new(1.6_f32, Color32::WHITE));
    let center = at - vec2(0., if small { 17. } else { 34. });
    let mut name = label
        .chars()
        .take(if small { 20 } else { 30 })
        .collect::<String>();
    if name.len() < label.len() {
        name.push('…')
    }
    let text = p.layout_no_wrap(
        name,
        egui::FontId::proportional(if small { 12. } else { 16. }),
        Color32::WHITE,
    );
    let rect = Rect::from_center_size(center, text.size());
    p.rect(
        rect.expand2(vec2(10., if small { 2. } else { 5. })),
        6.,
        Color32::from_rgb(10, 18, 32),
        Stroke::new(1_f32, Color32::from_rgb(98, 124, 145)),
        egui::StrokeKind::Inside,
    );
    p.galley(rect.min, text, Color32::WHITE);
}

pub(super) fn paint(ui: &egui::Ui, rect: Rect, s: &State, confirmed: bool) {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let enabled = s.config.settings.map_location;
    let exit = s
        .current
        .filter(|_| enabled && confirmed)
        .and_then(|id| s.quality.get(&id)?.map_exit.as_ref());
    let (cam, done) = camera(ui.ctx(), exit.and_then(position));
    let small = rect.height() < 245.;
    let anchor = pos2(
        rect.center().x,
        rect.top()
            + if small {
                rect.height() * 0.22
            } else {
                rect.height() * 0.28
            },
    );
    let width = egui::lerp(
        rect.width().min(rect.height() * 2.75)..=rect.width(),
        ease((cam.zoom - 1.) / 2.),
    );
    let scale_x = width * cam.zoom / 360.;
    let scale_y = egui::lerp(rect.height() * 0.80 / 180. ..=scale_x, (cam.zoom - 1.) / 7.);
    let project = |point: Pos2| {
        anchor
            + vec2(
                delta(point.x - cam.center.x) * scale_x,
                (cam.center.y - point.y) * scale_y,
            )
    };
    // Wrap at the antimeridian, but never repeat past either pole.
    let mut area = rect;
    area.min.x = area.min.x.max(anchor.x - scale_x * 180.);
    area.max.x = area.max.x.min(anchor.x + scale_x * 180.);
    area.min.y = area.min.y.max(anchor.y + (cam.center.y - 90.) * scale_y);
    area.max.y = area.max.y.min(anchor.y + (cam.center.y + 90.) * scale_y);
    let uv = |pt: Pos2| {
        pos2(
            (cam.center.x + 180. + (pt.x - anchor.x) / scale_x) / 360.,
            (90. - cam.center.y + (pt.y - anchor.y) / scale_y) / 180.,
        )
    };
    p.rect_filled(rect, 0., Color32::from_rgb(5, 15, 30));
    p.image(
        atlas(ui.ctx()).id(),
        area,
        Rect::from_min_max(uv(area.min), uv(area.max)),
        Color32::WHITE,
    );
    let mut mesh = egui::Mesh::default();
    let fade = egui::lerp(0.74..=1., ease((cam.zoom - 1.) / 2.));
    for (dy, alpha) in [(0., 0), (0.31, 15), (0.62, 160), (fade, 255), (1., 255)] {
        for x in [rect.left(), rect.right()] {
            mesh.colored_vertex(
                pos2(x, rect.top() + dy * rect.height()),
                Color32::from_rgba_unmultiplied(11, 16, 27, alpha),
            );
        }
    }
    for i in [0, 2, 4, 6] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    p.add(mesh);
    if let Some(loc) = exit.filter(|loc| done && position(loc).is_some()) {
        pin(&p, anchor, &caption(loc, s.config.settings.language), small);
    } else if enabled && !s.desired {
        for server in s.config.visible_servers() {
            let measured = s
                .quality
                .get(&server.id)
                .and_then(|q| q.map_exit.as_ref().or(q.location.as_ref()))
                .and_then(position);
            if let Some(pt) = measured.or_else(|| hint(server)) {
                p.circle(project(pt), 3., MUTED, Stroke::new(1_f32, BG));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geography::parse, subscription};

    #[test]
    fn exit_city_requires_a_valid_position_and_is_not_persisted() {
        let loc=parse(br#"{"ip":"203.0.113.1","country_code":"NL","city":"Amsterdam","latitude":52.37,"longitude":4.9}"#).unwrap();
        assert_eq!(caption(&loc, Language::Russian), "Амстердам");
        assert_eq!(position(&loc), Some(pos2(4.9, 52.37)));
        assert!(serde_json::to_value(&loc)
            .unwrap()
            .get("coordinates")
            .is_none());
        for fields in [
            r#""city":"Tokyo","latitude":91,"longitude":139"#,
            r#""latitude":35,"longitude":139"#,
            r#""city":"Tokyo","latitude":"invalid""#,
            r#""city":"Tokyo","latitude":0,"longitude":0"#,
        ] {
            let raw = format!(r#"{{"ip":"203.0.113.2","country_code":"JP",{fields}}}"#);
            let loc = parse(raw.as_bytes()).unwrap();
            assert_eq!(caption(&loc, Language::Russian), "Япония");
            assert_eq!(caption(&loc, Language::English), "Japan");
            assert_eq!(position(&loc), Some(country("JP").unwrap().point));
        }
    }

    #[test]
    fn replacement_subscription_changes_idle_hints_and_respects_filters() {
        let mut cfg = model::Config::default();
        let source = Some(uuid::Uuid::new_v4());
        let load = |cfg: &mut model::Config, name: &str| {
            let uri = format!(
                "vless://00000000-0000-0000-0000-000000000001@example.com:443?security=tls#{name}"
            );
            subscription::merge_import(cfg, subscription::parse_manual(&uri).unwrap(), source);
        };
        load(&mut cfg, "SMART-Германия");
        assert_eq!(
            cfg.visible_servers().find_map(hint),
            Some(country("DE").unwrap().point)
        );
        load(&mut cfg, "🇯🇵 LTE");
        assert_eq!(
            cfg.visible_servers().find_map(hint),
            Some(country("JP").unwrap().point)
        );
        cfg.settings.hide_lte = true;
        assert!(cfg.visible_servers().find_map(hint).is_none());
    }

    #[test]
    fn flight_zooms_out_moves_and_returns_to_overview() {
        let jp = country("JP").unwrap().point;
        let f = Flight {
            start: Camera {
                center: country("NL").unwrap().point,
                zoom: 8.,
            },
            target: Some(jp),
            since: 0.,
        };
        let (mid, done) = f.sample(0.57);
        assert!(!done && mid.zoom < 3. && mid.center.x > 10. && mid.center.x < 130.);
        let (end, done) = f.sample(1.2);
        assert!(done && end.center == jp && end.zoom == 8.);
        let reset = Flight {
            start: mid,
            target: None,
            since: 0.57,
        };
        assert_eq!(reset.sample(0.57).0.center, mid.center);
        assert_eq!(reset.sample(2.).0.center, WORLD.center);
        assert_eq!(delta(-179. - 179.), 2.);
    }
}
