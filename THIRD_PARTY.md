# Third-party components

The portable ZIP ships the original MIT Rust client and two network cores compiled from pinned upstream sources with dependency updates. They are separate processes configured via stdin. The ZIP includes upstream notices and the corresponding sources with updated go.mod and go.sum, module inventories and the Windows build script in `core-sources/`. The GitHub CLI verifier is also rebuilt from source. Go and other embedded dependencies retain their own licenses.

- Xray-core 26.11.9, MPL-2.0. [Source and license](https://github.com/XTLS/Xray-core/tree/v26.11.9)
- sing-box 1.14.9, GPL-3.0-or-later. The full GPL text is included in `licenses/GPL-3.0.txt`. [Source and license](https://github.com/SagerNet/sing-box/tree/v1.14.9)

- GitHub CLI 2.107.0, MIT. The update verifier ships with its license and the Sigstore trust roots in `verifier/`. [Source and license](https://github.com/cli/cli/tree/v2.107.0)

- Embedded atlas and country labels adapted from [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/) (public domain). To rebuild, run `python scripts/world.py ne_50m_admin_0_countries.geojson SR_50M.zip` with [1:50m admin-0 boundaries](https://github.com/nvkelso/natural-earth-vector/blob/master/geojson/ne_50m_admin_0_countries.geojson) and [1:50m shaded relief](https://naturalearth.s3.amazonaws.com/50m_raster/SR_50M.zip). The offline generator supplements small territories, rasterizes borders, shades relief and quantizes the palette.

- Country codes and land borders from [GeoDataSource](https://github.com/geodatasource/country-borders), CSV blob `88d256e246c828a0e071252574d54c7b929003ea`. The table in `src/geography.rs` groups and sorts ISO country codes by shared border and omits names. This adapted table remains under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

This inventory comes from Cargo.lock/metadata and includes target-specific/build-only dependencies not necessarily linked into Windows. The portable ZIP combines crate license and notice files in `licenses/RUST-NOTICES.txt`. Each text is reproduced verbatim with the original relative paths listed above it. Identical texts appear once. It is not an independent legal/security audit.

| Crate | Version | Declared license | Source |
|---|---|---|---|
| ab_glyph | 0.2.32 | Apache-2.0 | [source](https://crates.io/crates/ab_glyph/0.2.32) |
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 | [source](https://crates.io/crates/ab_glyph_rasterizer/0.1.10) |
| addr2line | 0.27.1 | Apache-2.0 OR MIT | [source](https://crates.io/crates/addr2line/0.27.1) |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | [source](https://crates.io/crates/adler2/2.0.1) |
| ahash | 0.8.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ahash/0.8.12) |
| android-activity | 0.6.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/android-activity/0.6.1) |
| android-properties | 0.2.2 | MIT | [source](https://crates.io/crates/android-properties/0.2.2) |
| android_system_properties | 0.1.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/android_system_properties/0.1.6) |
| anyhow | 1.0.95 | MIT OR Apache-2.0 | [source](https://crates.io/crates/anyhow/1.0.95) |
| arboard | 3.7.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/arboard/3.7.0) |
| arraydeque | 0.5.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/arraydeque/0.5.1) |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | [source](https://crates.io/crates/arrayvec/0.7.8) |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/as-raw-xcb-connection/1.0.1) |
| ash | 0.38.0+1.3.281 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ash/0.38.0+1.3.281) |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | [source](https://crates.io/crates/atomic-waker/1.1.2) |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | [source](https://crates.io/crates/autocfg/1.5.1) |
| backtrace | 0.3.77 | MIT OR Apache-2.0 | [source](https://crates.io/crates/backtrace/0.3.77) |
| base64 | 0.22.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/base64/0.22.1) |
| bit-set | 0.8.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/bit-set/0.8.0) |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/bit-vec/0.8.0) |
| bitflags | 1.3.2 | MIT/Apache-2.0 | [source](https://crates.io/crates/bitflags/1.3.2) |
| bitflags | 2.9.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/bitflags/2.9.4) |
| block | 0.1.6 | MIT | [source](https://crates.io/crates/block/0.1.6) |
| block2 | 0.5.1 | MIT | [source](https://crates.io/crates/block2/0.5.1) |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/bumpalo/3.20.4) |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/bytemuck/1.25.2) |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/bytemuck_derive/1.12.1) |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | [source](https://crates.io/crates/byteorder-lite/0.1.0) |
| bytes | 1.12.1 | MIT | [source](https://crates.io/crates/bytes/1.12.1) |
| calloop | 0.13.0 | MIT | [source](https://crates.io/crates/calloop/0.13.0) |
| calloop | 0.14.5 | MIT | [source](https://crates.io/crates/calloop/0.14.5) |
| calloop-wayland-source | 0.3.0 | MIT | [source](https://crates.io/crates/calloop-wayland-source/0.3.0) |
| calloop-wayland-source | 0.4.1 | MIT | [source](https://crates.io/crates/calloop-wayland-source/0.4.1) |
| cc | 1.11.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/cc/1.11.2) |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/cfg-if/1.0.5) |
| cfg_aliases | 0.2.2 | MIT | [source](https://crates.io/crates/cfg_aliases/0.2.2) |
| cgl | 0.3.2 | MIT / Apache-2.0 | [source](https://crates.io/crates/cgl/0.3.2) |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/chacha20/0.10.2) |
| clipboard-win | 5.4.3 | BSL-1.0 | [source](https://crates.io/crates/clipboard-win/5.4.3) |
| codespan-reporting | 0.11.1 | Apache-2.0 | [source](https://crates.io/crates/codespan-reporting/0.11.1) |
| combine | 4.6.9 | MIT | [source](https://crates.io/crates/combine/4.6.9) |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/concurrent-queue/2.5.0) |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/core-foundation/0.9.4) |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | [source](https://crates.io/crates/core-foundation-sys/0.8.7) |
| core-graphics | 0.23.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/core-graphics/0.23.2) |
| core-graphics-types | 0.1.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/core-graphics-types/0.1.3) |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/cpufeatures/0.3.1) |
| crc32fast | 1.5.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/crc32fast/1.5.5) |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | [source](https://crates.io/crates/crossbeam-utils/0.8.23) |
| crunchy | 0.2.4 | MIT | [source](https://crates.io/crates/crunchy/0.2.4) |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/cursor-icon/1.2.0) |
| dispatch | 0.2.0 | MIT | [source](https://crates.io/crates/dispatch/0.2.0) |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/dispatch2/0.3.1) |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | [source](https://crates.io/crates/displaydoc/0.2.7) |
| dlib | 0.5.3 | MIT | [source](https://crates.io/crates/dlib/0.5.3) |
| document-features | 0.2.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/document-features/0.2.12) |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/downcast-rs/1.2.1) |
| dpi | 0.1.2 | Apache-2.0 AND MIT | [source](https://crates.io/crates/dpi/0.1.2) |
| ecolor | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ecolor/0.31.1) |
| eframe | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/eframe/0.31.1) |
| egui | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/egui/0.31.1) |
| egui-wgpu | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/egui-wgpu/0.31.1) |
| egui-winit | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/egui-winit/0.31.1) |
| egui_glow | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/egui_glow/0.31.1) |
| either | 1.19.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/either/1.19.0) |
| emath | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/emath/0.31.1) |
| epaint | 0.31.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/epaint/0.31.1) |
| epaint_default_fonts | 0.31.1 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | [source](https://crates.io/crates/epaint_default_fonts/0.31.1) |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | [source](https://crates.io/crates/equivalent/1.0.3) |
| errno | 0.3.15 | MIT OR Apache-2.0 | [source](https://crates.io/crates/errno/0.3.15) |
| error-code | 3.4.0 | BSL-1.0 | [source](https://crates.io/crates/error-code/3.4.0) |
| fax | 0.2.7 | MIT | [source](https://crates.io/crates/fax/0.2.7) |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | [source](https://crates.io/crates/fdeflate/0.3.7) |
| find-msvc-tools | 0.1.15 | MIT OR Apache-2.0 | [source](https://crates.io/crates/find-msvc-tools/0.1.15) |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | [source](https://crates.io/crates/flate2/1.1.11) |
| foldhash | 0.1.5 | Zlib | [source](https://crates.io/crates/foldhash/0.1.5) |
| foldhash | 0.2.0 | Zlib | [source](https://crates.io/crates/foldhash/0.2.0) |
| foreign-types | 0.5.0 | MIT/Apache-2.0 | [source](https://crates.io/crates/foreign-types/0.5.0) |
| foreign-types-macros | 0.2.4 | MIT/Apache-2.0 | [source](https://crates.io/crates/foreign-types-macros/0.2.4) |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/foreign-types-shared/0.3.1) |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/form_urlencoded/1.2.3) |
| fs2 | 0.4.3 | MIT/Apache-2.0 | [source](https://crates.io/crates/fs2/0.4.3) |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-channel/0.3.34) |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-core/0.3.34) |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-io/0.3.34) |
| futures-macro | 0.3.31 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-macro/0.3.31) |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-sink/0.3.34) |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-task/0.3.34) |
| futures-util | 0.3.31 | MIT OR Apache-2.0 | [source](https://crates.io/crates/futures-util/0.3.31) |
| gethostname | 1.1.0 | Apache-2.0 | [source](https://crates.io/crates/gethostname/1.1.0) |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | [source](https://crates.io/crates/getrandom/0.2.17) |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/getrandom/0.3.4) |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/getrandom/0.4.3) |
| gimli | 0.34.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/gimli/0.34.0) |
| gl_generator | 0.14.0 | Apache-2.0 | [source](https://crates.io/crates/gl_generator/0.14.0) |
| glow | 0.16.0 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/glow/0.16.0) |
| glutin | 0.32.3 | Apache-2.0 | [source](https://crates.io/crates/glutin/0.32.3) |
| glutin-winit | 0.5.0 | MIT | [source](https://crates.io/crates/glutin-winit/0.5.0) |
| glutin_egl_sys | 0.7.1 | Apache-2.0 | [source](https://crates.io/crates/glutin_egl_sys/0.7.1) |
| glutin_glx_sys | 0.6.1 | Apache-2.0 | [source](https://crates.io/crates/glutin_glx_sys/0.6.1) |
| glutin_wgl_sys | 0.6.1 | Apache-2.0 | [source](https://crates.io/crates/glutin_wgl_sys/0.6.1) |
| gpu-alloc | 0.6.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/gpu-alloc/0.6.2) |
| gpu-alloc-types | 0.3.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/gpu-alloc-types/0.3.1) |
| gpu-descriptor | 0.3.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/gpu-descriptor/0.3.2) |
| gpu-descriptor-types | 0.2.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/gpu-descriptor-types/0.2.0) |
| half | 2.7.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/half/2.7.1) |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/hashbrown/0.15.5) |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/hashbrown/0.17.1) |
| hashlink | 0.12.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/hashlink/0.12.3) |
| heck | 0.5.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/heck/0.5.0) |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/hermit-abi/0.5.3) |
| hexf-parse | 0.2.1 | CC0-1.0 | [source](https://crates.io/crates/hexf-parse/0.2.1) |
| http | 1.5.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/http/1.5.0) |
| http-body | 1.1.0 | MIT | [source](https://crates.io/crates/http-body/1.1.0) |
| http-body-util | 0.1.5 | MIT | [source](https://crates.io/crates/http-body-util/0.1.5) |
| httpdate | 1.0.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/httpdate/1.0.3) |
| httparse | 1.10.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/httparse/1.10.1) |
| hyper | 1.12.0 | MIT | [source](https://crates.io/crates/hyper/1.12.0) |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT | [source](https://crates.io/crates/hyper-rustls/0.27.10) |
| hyper-util | 0.1.21 | MIT | [source](https://crates.io/crates/hyper-util/0.1.21) |
| icu_collections | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_collections/2.4.0) |
| icu_locale_core | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_locale_core/2.4.0) |
| icu_normalizer | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_normalizer/2.4.0) |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_normalizer_data/2.4.0) |
| icu_properties | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_properties/2.4.0) |
| icu_properties_data | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_properties_data/2.4.0) |
| icu_provider | 2.4.0 | Unicode-3.0 | [source](https://crates.io/crates/icu_provider/2.4.0) |
| idna | 1.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/idna/1.1.0) |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | [source](https://crates.io/crates/idna_adapter/1.2.2) |
| image | 0.25.10 | MIT OR Apache-2.0 | [source](https://crates.io/crates/image/0.25.10) |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | [source](https://crates.io/crates/indexmap/2.14.2) |
| ipnet | 2.12.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ipnet/2.12.2) |
| itoa | 1.0.19 | MIT OR Apache-2.0 | [source](https://crates.io/crates/itoa/1.0.19) |
| jni | 0.22.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jni/0.22.4) |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jni-macros/0.22.4) |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jni-sys/0.3.1) |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jni-sys/0.4.1) |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jni-sys-macros/0.4.1) |
| jobserver | 0.1.35 | MIT OR Apache-2.0 | [source](https://crates.io/crates/jobserver/0.1.35) |
| js-sys | 0.3.107 | MIT OR Apache-2.0 | [source](https://crates.io/crates/js-sys/0.3.107) |
| khronos-egl | 6.0.0 | MIT/Apache-2.0 | [source](https://crates.io/crates/khronos-egl/6.0.0) |
| khronos_api | 3.1.0 | Apache-2.0 | [source](https://crates.io/crates/khronos_api/3.1.0) |
| libc | 0.2.191 | MIT OR Apache-2.0 | [source](https://crates.io/crates/libc/0.2.191) |
| libloading | 0.8.9 | ISC | [source](https://crates.io/crates/libloading/0.8.9) |
| libredox | 0.1.25 | MIT | [source](https://crates.io/crates/libredox/0.1.25) |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/linux-raw-sys/0.12.1) |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/linux-raw-sys/0.4.15) |
| litemap | 0.8.3 | Unicode-3.0 | [source](https://crates.io/crates/litemap/0.8.3) |
| litrs | 1.0.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/litrs/1.0.1) |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | [source](https://crates.io/crates/lock_api/0.4.14) |
| log | 0.4.35 | MIT OR Apache-2.0 | [source](https://crates.io/crates/log/0.4.35) |
| lru-slab | 0.1.3 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/lru-slab/0.1.3) |
| malloc_buf | 0.0.6 | MIT | [source](https://crates.io/crates/malloc_buf/0.0.6) |
| memchr | 2.8.3 | Unlicense OR MIT | [source](https://crates.io/crates/memchr/2.8.3) |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/memmap2/0.9.12) |
| memoffset | 0.9.1 | MIT | [source](https://crates.io/crates/memoffset/0.9.1) |
| metal | 0.31.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/metal/0.31.0) |
| mime | 0.3.18 | MIT OR Apache-2.0 | [source](https://crates.io/crates/mime/0.3.18) |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | [source](https://crates.io/crates/miniz_oxide/0.8.9) |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | [source](https://crates.io/crates/miniz_oxide/0.9.1) |
| mio | 1.2.5 | MIT | [source](https://crates.io/crates/mio/1.2.5) |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 | [source](https://crates.io/crates/moxcms/0.8.1) |
| naga | 24.0.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/naga/24.0.0) |
| ndk | 0.9.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ndk/0.9.0) |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ndk-context/0.1.1) |
| ndk-sys | 0.5.0+25.2.9519653 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ndk-sys/0.5.0+25.2.9519653) |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ndk-sys/0.6.0+11769913) |
| nohash-hasher | 0.2.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/nohash-hasher/0.2.0) |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | [source](https://crates.io/crates/num-traits/0.2.19) |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | [source](https://crates.io/crates/num_enum/0.7.6) |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | [source](https://crates.io/crates/num_enum_derive/0.7.6) |
| objc | 0.2.7 | MIT | [source](https://crates.io/crates/objc/0.2.7) |
| objc-sys | 0.3.5 | MIT | [source](https://crates.io/crates/objc-sys/0.3.5) |
| objc2 | 0.5.3 | MIT | [source](https://crates.io/crates/objc2/0.5.3) |
| objc2 | 0.6.5 | MIT | [source](https://crates.io/crates/objc2/0.6.5) |
| objc2-app-kit | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-app-kit/0.2.2) |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/objc2-app-kit/0.3.2) |
| objc2-cloud-kit | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-cloud-kit/0.2.2) |
| objc2-contacts | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-contacts/0.2.2) |
| objc2-core-data | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-core-data/0.2.2) |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/objc2-core-foundation/0.3.2) |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/objc2-core-graphics/0.3.2) |
| objc2-core-image | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-core-image/0.2.2) |
| objc2-core-location | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-core-location/0.2.2) |
| objc2-encode | 4.1.0 | MIT | [source](https://crates.io/crates/objc2-encode/4.1.0) |
| objc2-foundation | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-foundation/0.2.2) |
| objc2-foundation | 0.3.2 | MIT | [source](https://crates.io/crates/objc2-foundation/0.3.2) |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/objc2-io-surface/0.3.2) |
| objc2-link-presentation | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-link-presentation/0.2.2) |
| objc2-metal | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-metal/0.2.2) |
| objc2-quartz-core | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-quartz-core/0.2.2) |
| objc2-symbols | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-symbols/0.2.2) |
| objc2-ui-kit | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-ui-kit/0.2.2) |
| objc2-uniform-type-identifiers | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-uniform-type-identifiers/0.2.2) |
| objc2-user-notifications | 0.2.2 | MIT | [source](https://crates.io/crates/objc2-user-notifications/0.2.2) |
| object | 0.40.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/object/0.40.0) |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/once_cell/1.21.4) |
| orbclient | 0.3.55 | MIT | [source](https://crates.io/crates/orbclient/0.3.55) |
| ordered-float | 4.6.0 | MIT | [source](https://crates.io/crates/ordered-float/4.6.0) |
| owned_ttf_parser | 0.25.1 | Apache-2.0 | [source](https://crates.io/crates/owned_ttf_parser/0.25.1) |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/parking_lot/0.12.5) |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/parking_lot_core/0.9.12) |
| paste | 1.0.15 | MIT OR Apache-2.0 | [source](https://crates.io/crates/paste/1.0.15) |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/percent-encoding/2.3.2) |
| pin-project | 1.1.13 | Apache-2.0 OR MIT | [source](https://crates.io/crates/pin-project/1.1.13) |
| pin-project-internal | 1.1.13 | Apache-2.0 OR MIT | [source](https://crates.io/crates/pin-project-internal/1.1.13) |
| pin-project-lite | 0.2.17 | Apache-2.0 OR MIT | [source](https://crates.io/crates/pin-project-lite/0.2.17) |
| pin-utils | 0.1.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/pin-utils/0.1.1) |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | [source](https://crates.io/crates/pkg-config/0.3.34) |
| plain | 0.2.3 | MIT/Apache-2.0 | [source](https://crates.io/crates/plain/0.2.3) |
| png | 0.18.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/png/0.18.1) |
| polling | 3.11.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/polling/3.11.0) |
| potential_utf | 0.1.6 | Unicode-3.0 | [source](https://crates.io/crates/potential_utf/0.1.6) |
| proc-macro-crate | 3.4.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/proc-macro-crate/3.4.0) |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | [source](https://crates.io/crates/proc-macro2/1.0.107) |
| profiling | 1.0.18 | MIT OR Apache-2.0 | [source](https://crates.io/crates/profiling/1.0.18) |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 | [source](https://crates.io/crates/pxfm/0.1.30) |
| quick-error | 2.0.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/quick-error/2.0.1) |
| quick-xml | 0.41.0 | MIT | [source](https://crates.io/crates/quick-xml/0.41.0) |
| quinn | 0.11.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/quinn/0.11.12) |
| quinn-proto | 0.11.19 | MIT OR Apache-2.0 | [source](https://crates.io/crates/quinn-proto/0.11.19) |
| quinn-udp | 0.5.16 | MIT OR Apache-2.0 | [source](https://crates.io/crates/quinn-udp/0.5.16) |
| quote | 1.0.47 | MIT OR Apache-2.0 | [source](https://crates.io/crates/quote/1.0.47) |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | [source](https://crates.io/crates/r-efi/5.3.0) |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | [source](https://crates.io/crates/r-efi/6.0.0) |
| rand | 0.10.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rand/0.10.4) |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rand_core/0.10.1) |
| rand_pcg | 0.10.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rand_pcg/0.10.2) |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/raw-window-handle/0.6.2) |
| redox_syscall | 0.4.1 | MIT | [source](https://crates.io/crates/redox_syscall/0.4.1) |
| redox_syscall | 0.5.18 | MIT | [source](https://crates.io/crates/redox_syscall/0.5.18) |
| redox_syscall | 0.9.5 | MIT | [source](https://crates.io/crates/redox_syscall/0.9.5) |
| renderdoc-sys | 1.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/renderdoc-sys/1.1.0) |
| reqwest | 0.12.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/reqwest/0.12.12) |
| ring | 0.17.14 | Apache-2.0 AND ISC | [source](https://crates.io/crates/ring/0.17.14) |
| rustc-demangle | 0.1.28 | MIT/Apache-2.0 | [source](https://crates.io/crates/rustc-demangle/0.1.28) |
| rustc-hash | 1.1.0 | Apache-2.0/MIT | [source](https://crates.io/crates/rustc-hash/1.1.0) |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT | [source](https://crates.io/crates/rustc-hash/2.1.3) |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rustc_version/0.4.1) |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/rustix/0.38.44) |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/rustix/1.1.6) |
| rustls | 0.23.46 | Apache-2.0 OR ISC OR MIT | [source](https://crates.io/crates/rustls/0.23.46) |
| rustls-pemfile | 2.2.0 | Apache-2.0 OR ISC OR MIT | [source](https://crates.io/crates/rustls-pemfile/2.2.0) |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rustls-pki-types/1.16.0) |
| rustls-webpki | 0.103.17 | ISC | [source](https://crates.io/crates/rustls-webpki/0.103.17) |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | [source](https://crates.io/crates/rustversion/1.0.23) |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | [source](https://crates.io/crates/ryu/1.0.23) |
| same-file | 1.0.6 | Unlicense/MIT | [source](https://crates.io/crates/same-file/1.0.6) |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/scoped-tls/1.0.1) |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/scopeguard/1.2.0) |
| semver | 1.0.28 | MIT OR Apache-2.0 | [source](https://crates.io/crates/semver/1.0.28) |
| serde | 1.0.228 | MIT OR Apache-2.0 | [source](https://crates.io/crates/serde/1.0.228) |
| serde_core | 1.0.228 | MIT OR Apache-2.0 | [source](https://crates.io/crates/serde_core/1.0.228) |
| serde_derive | 1.0.228 | MIT OR Apache-2.0 | [source](https://crates.io/crates/serde_derive/1.0.228) |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | [source](https://crates.io/crates/serde_json/1.0.157) |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/serde_urlencoded/0.7.1) |
| shlex | 2.0.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/shlex/2.0.1) |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 | [source](https://crates.io/crates/signal-hook-registry/1.4.8) |
| simd-adler32 | 0.3.10 | MIT | [source](https://crates.io/crates/simd-adler32/0.3.10) |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/simd_cesu8/1.2.0) |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/simdutf8/0.1.5) |
| slab | 0.4.12 | MIT | [source](https://crates.io/crates/slab/0.4.12) |
| slotmap | 1.1.1 | Zlib | [source](https://crates.io/crates/slotmap/1.1.1) |
| smallvec | 1.16.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/smallvec/1.16.5) |
| smithay-client-toolkit | 0.19.2 | MIT | [source](https://crates.io/crates/smithay-client-toolkit/0.19.2) |
| smithay-client-toolkit | 0.20.0 | MIT | [source](https://crates.io/crates/smithay-client-toolkit/0.20.0) |
| smithay-clipboard | 0.7.3 | MIT | [source](https://crates.io/crates/smithay-clipboard/0.7.3) |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/smol_str/0.2.2) |
| socket2 | 0.5.10 | MIT OR Apache-2.0 | [source](https://crates.io/crates/socket2/0.5.10) |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/socket2/0.6.5) |
| spirv | 0.3.0+sdk-1.3.268.0 | Apache-2.0 | [source](https://crates.io/crates/spirv/0.3.0+sdk-1.3.268.0) |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/stable_deref_trait/1.2.1) |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/static_assertions/1.1.0) |
| strum | 0.26.3 | MIT | [source](https://crates.io/crates/strum/0.26.3) |
| strum_macros | 0.26.4 | MIT | [source](https://crates.io/crates/strum_macros/0.26.4) |
| subtle | 2.6.1 | BSD-3-Clause | [source](https://crates.io/crates/subtle/2.6.1) |
| syn | 2.0.119 | MIT OR Apache-2.0 | [source](https://crates.io/crates/syn/2.0.119) |
| syn | 3.0.10 | MIT OR Apache-2.0 | [source](https://crates.io/crates/syn/3.0.10) |
| sync_wrapper | 1.0.2 | Apache-2.0 | [source](https://crates.io/crates/sync_wrapper/1.0.2) |
| synstructure | 0.14.0 | MIT | [source](https://crates.io/crates/synstructure/0.14.0) |
| termcolor | 1.4.1 | Unlicense OR MIT | [source](https://crates.io/crates/termcolor/1.4.1) |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | [source](https://crates.io/crates/thiserror/1.0.69) |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | [source](https://crates.io/crates/thiserror/2.0.21) |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | [source](https://crates.io/crates/thiserror-impl/1.0.69) |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | [source](https://crates.io/crates/thiserror-impl/2.0.21) |
| tiff | 0.11.3 | MIT | [source](https://crates.io/crates/tiff/0.11.3) |
| tinystr | 0.8.5 | Unicode-3.0 | [source](https://crates.io/crates/tinystr/0.8.5) |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | [source](https://crates.io/crates/tinyvec/1.13.3) |
| tokio | 1.43.0 | MIT | [source](https://crates.io/crates/tokio/1.43.0) |
| tokio-macros | 2.5.0 | MIT | [source](https://crates.io/crates/tokio-macros/2.5.0) |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/tokio-rustls/0.26.6) |
| tokio-socks | 0.5.3 | MIT | [source](https://crates.io/crates/tokio-socks/0.5.3) |
| tokio-util | 0.7.17 | MIT | [source](https://crates.io/crates/tokio-util/0.7.17) |
| toml_datetime | 0.7.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/toml_datetime/0.7.0) |
| toml_edit | 0.23.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/toml_edit/0.23.4) |
| toml_parser | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/toml_parser/1.1.5+spec-1.1.0) |
| tower | 0.5.3 | MIT | [source](https://crates.io/crates/tower/0.5.3) |
| tower-layer | 0.3.3 | MIT | [source](https://crates.io/crates/tower-layer/0.3.3) |
| tower-service | 0.3.3 | MIT | [source](https://crates.io/crates/tower-service/0.3.3) |
| tracing | 0.1.44 | MIT | [source](https://crates.io/crates/tracing/0.1.44) |
| tracing-core | 0.1.36 | MIT | [source](https://crates.io/crates/tracing-core/0.1.36) |
| try-lock | 0.2.5 | MIT | [source](https://crates.io/crates/try-lock/0.2.5) |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/ttf-parser/0.25.1) |
| type-map | 0.5.1 | MIT/Apache-2.0 | [source](https://crates.io/crates/type-map/0.5.1) |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | [source](https://crates.io/crates/unicode-ident/1.0.27) |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | [source](https://crates.io/crates/unicode-segmentation/1.13.3) |
| unicode-width | 0.1.14 | MIT OR Apache-2.0 | [source](https://crates.io/crates/unicode-width/0.1.14) |
| unicode-xid | 0.2.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/unicode-xid/0.2.6) |
| untrusted | 0.9.0 | ISC | [source](https://crates.io/crates/untrusted/0.9.0) |
| url | 2.5.9 | MIT OR Apache-2.0 | [source](https://crates.io/crates/url/2.5.9) |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/utf8_iter/1.1.0) |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | [source](https://crates.io/crates/utf_types/1.0.0) |
| uuid | 1.12.1 | Apache-2.0 OR MIT | [source](https://crates.io/crates/uuid/1.12.1) |
| version_check | 0.9.5 | MIT/Apache-2.0 | [source](https://crates.io/crates/version_check/0.9.5) |
| walkdir | 2.5.0 | Unlicense/MIT | [source](https://crates.io/crates/walkdir/2.5.0) |
| want | 0.3.2 | MIT | [source](https://crates.io/crates/want/0.3.2) |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/wasi/0.11.1+wasi-snapshot-preview1) |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/wasip2/1.0.4+wasi-0.2.12) |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-bindgen/0.2.130) |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-bindgen-futures/0.4.80) |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-bindgen-macro/0.2.130) |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-bindgen-macro-support/0.2.130) |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-bindgen-shared/0.2.130) |
| wasm-streams | 0.4.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wasm-streams/0.4.2) |
| wayland-backend | 0.3.17 | MIT | [source](https://crates.io/crates/wayland-backend/0.3.17) |
| wayland-client | 0.31.15 | MIT | [source](https://crates.io/crates/wayland-client/0.31.15) |
| wayland-csd-frame | 0.3.0 | MIT | [source](https://crates.io/crates/wayland-csd-frame/0.3.0) |
| wayland-cursor | 0.31.14 | MIT | [source](https://crates.io/crates/wayland-cursor/0.31.14) |
| wayland-protocols | 0.32.13 | MIT | [source](https://crates.io/crates/wayland-protocols/0.32.13) |
| wayland-protocols-experimental | 20250721.0.1 | MIT | [source](https://crates.io/crates/wayland-protocols-experimental/20250721.0.1) |
| wayland-protocols-misc | 0.3.12 | MIT | [source](https://crates.io/crates/wayland-protocols-misc/0.3.12) |
| wayland-protocols-plasma | 0.3.12 | MIT | [source](https://crates.io/crates/wayland-protocols-plasma/0.3.12) |
| wayland-protocols-wlr | 0.3.12 | MIT | [source](https://crates.io/crates/wayland-protocols-wlr/0.3.12) |
| wayland-scanner | 0.31.11 | MIT | [source](https://crates.io/crates/wayland-scanner/0.31.11) |
| wayland-sys | 0.31.11 | MIT | [source](https://crates.io/crates/wayland-sys/0.31.11) |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | [source](https://crates.io/crates/web-sys/0.3.107) |
| web-time | 1.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/web-time/1.1.0) |
| webbrowser | 1.2.7 | MIT OR Apache-2.0 | [source](https://crates.io/crates/webbrowser/1.2.7) |
| webpki-roots | 0.26.11 | CDLA-Permissive-2.0 | [source](https://crates.io/crates/webpki-roots/0.26.11) |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | [source](https://crates.io/crates/webpki-roots/1.0.12) |
| weezl | 0.1.12 | MIT OR Apache-2.0 | [source](https://crates.io/crates/weezl/0.1.12) |
| wgpu | 24.0.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wgpu/24.0.5) |
| wgpu-core | 24.0.5 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wgpu-core/24.0.5) |
| wgpu-hal | 24.0.4 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wgpu-hal/24.0.4) |
| wgpu-types | 24.0.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/wgpu-types/24.0.0) |
| winapi | 0.3.9 | MIT/Apache-2.0 | [source](https://crates.io/crates/winapi/0.3.9) |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 | [source](https://crates.io/crates/winapi-i686-pc-windows-gnu/0.4.0) |
| winapi-util | 0.1.11 | Unlicense OR MIT | [source](https://crates.io/crates/winapi-util/0.1.11) |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 | [source](https://crates.io/crates/winapi-x86_64-pc-windows-gnu/0.4.0) |
| windows | 0.58.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows/0.58.0) |
| windows-core | 0.58.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-core/0.58.0) |
| windows-implement | 0.58.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-implement/0.58.0) |
| windows-interface | 0.58.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-interface/0.58.0) |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-link/0.2.1) |
| windows-registry | 0.2.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-registry/0.2.0) |
| windows-result | 0.2.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-result/0.2.0) |
| windows-strings | 0.1.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-strings/0.1.0) |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-sys/0.52.0) |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-sys/0.59.0) |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-sys/0.61.2) |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows-targets/0.52.6) |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_aarch64_gnullvm/0.52.6) |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_aarch64_msvc/0.52.6) |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_i686_gnu/0.52.6) |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_i686_gnullvm/0.52.6) |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_i686_msvc/0.52.6) |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_x86_64_gnu/0.52.6) |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_x86_64_gnullvm/0.52.6) |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | [source](https://crates.io/crates/windows_x86_64_msvc/0.52.6) |
| winit | 0.30.13 | Apache-2.0 | [source](https://crates.io/crates/winit/0.30.13) |
| winnow | 0.7.15 | MIT | [source](https://crates.io/crates/winnow/0.7.15) |
| winnow | 1.0.5 | MIT | [source](https://crates.io/crates/winnow/1.0.5) |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [source](https://crates.io/crates/wit-bindgen/0.57.1) |
| writeable | 0.6.4 | Unicode-3.0 | [source](https://crates.io/crates/writeable/0.6.4) |
| x11-dl | 2.21.0 | MIT | [source](https://crates.io/crates/x11-dl/2.21.0) |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/x11rb/0.13.2) |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/x11rb-protocol/0.13.2) |
| xcursor | 0.3.11 | MIT | [source](https://crates.io/crates/xcursor/0.3.11) |
| xkbcommon-dl | 0.4.2 | MIT | [source](https://crates.io/crates/xkbcommon-dl/0.4.2) |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/xkeysym/0.2.1) |
| xml-rs | 0.8.29 | MIT | [source](https://crates.io/crates/xml-rs/0.8.29) |
| yaml-rust2 | 0.13.2 | MIT OR Apache-2.0 | [source](https://crates.io/crates/yaml-rust2/0.13.2) |
| yoke | 0.8.4 | Unicode-3.0 | [source](https://crates.io/crates/yoke/0.8.4) |
| yoke-derive | 0.8.4 | Unicode-3.0 | [source](https://crates.io/crates/yoke-derive/0.8.4) |
| zerocopy | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT | [source](https://crates.io/crates/zerocopy/0.8.63) |
| zerocopy-derive | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT | [source](https://crates.io/crates/zerocopy-derive/0.8.63) |
| zerofrom | 0.1.8 | Unicode-3.0 | [source](https://crates.io/crates/zerofrom/0.1.8) |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | [source](https://crates.io/crates/zerofrom-derive/0.1.8) |
| zeroize | 1.8.1 | Apache-2.0 OR MIT | [source](https://crates.io/crates/zeroize/1.8.1) |
| zerotrie | 0.2.5 | Unicode-3.0 | [source](https://crates.io/crates/zerotrie/0.2.5) |
| zerovec | 0.11.9 | Unicode-3.0 | [source](https://crates.io/crates/zerovec/0.11.9) |
| zerovec-derive | 0.11.7 | Unicode-3.0 | [source](https://crates.io/crates/zerovec-derive/0.11.7) |
| zlib-rs | 0.6.8 | Zlib | [source](https://crates.io/crates/zlib-rs/0.6.8) |
| zmij | 1.0.23 | MIT | [source](https://crates.io/crates/zmij/1.0.23) |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/zune-core/0.5.3) |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | [source](https://crates.io/crates/zune-jpeg/0.5.15) |
