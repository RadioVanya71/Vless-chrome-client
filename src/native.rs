use crate::{
    model::State,
    proxy::Ports,
    routing::{self, Action, Match, Rule},
};
use serde::{Deserialize, Serialize};
mod panel;
pub(crate) use panel::dispatch;

pub const HOST: &str = "com.radiovanya.vless_client";
pub const EXTENSION_ORIGIN: &str = "chrome-extension://bmpdgpekoecdllipaagnmnmgipmfpphk/";

// A store upload receives its own ID from Google. Do not treat the
// unpacked development key as a published Chrome Web Store listing.
fn valid_store_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}
pub fn store_id() -> Option<&'static str> {
    option_env!("CHROME_WEB_STORE_ID").filter(|id| valid_store_id(id))
}

pub fn extension_origin() -> String {
    store_id().map_or_else(
        || EXTENSION_ORIGIN.into(),
        |id| format!("chrome-extension://{id}/"),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserScope {
    #[default]
    Http,
    Selected,
    Except,
    Off,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Dashboard {},
    ShowClient {},
    InstallUpdate {
        version: String,
    },
    Connect {},
    Disconnect {},
    CheckAll {},
    Select {
        id: uuid::Uuid,
    },
    AutoPreferences {
        options: crate::geography::AutoOptions,
    },
    ForgetExit {},
    SetMode {
        mode: crate::model::Mode,
    },
    SetAuto {
        id: Option<uuid::Uuid>,
        enabled: bool,
    },
    Import {
        text: String,
    },
    SelectSubscription {
        id: Option<uuid::Uuid>,
    },
    DeleteSubscription {
        id: uuid::Uuid,
    },
    Refresh {
        id: Option<uuid::Uuid>,
    },
    Status {},
    Sync {
        applied_port: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extension_version: Option<String>,
        #[serde(default)]
        scope: BrowserScope,
    },
    AddDomain {
        domain: String,
    },
    RemoveDomain {
        domain: String,
    },
    ReplaceRules {
        rules: Vec<Rule>,
    },
}

#[derive(Serialize, Default)]
pub struct Reply {
    #[serde(skip_serializing_if = "Option::is_none")]
    dashboard: Option<Box<panel::Dashboard>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    update_available: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_version: Option<&'static str>,
    can_reload: bool,
    pub released: bool,
    pub use_proxy: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    pub server: Option<String>,
    pub core: Option<&'static str>,
    pub ports: Option<Ports>,
    pub rules: Vec<Rule>,
}

impl Reply {
    fn ack() -> Self {
        Self::default()
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            dashboard: None,
            update_available: None,
            client_version: None,
            can_reload: false,
            released: false,
            use_proxy: false,
            error: Some(text.into()),
            status: None,
            server: None,
            core: None,
            ports: None,
            rules: vec![],
        }
    }

    fn status(state: &State) -> Self {
        let server = state
            .config
            .visible_servers()
            .find(|s| Some(s.id) == state.current);
        Self {
            dashboard: None,
            update_available: None,
            client_version: None,
            can_reload: false,
            released: false,
            use_proxy: state.config.settings.main_chrome && state.desired && state.proxy_ready,
            error: None,
            status: Some(state.status.clone()),
            server: server.map(|s| {
                s.label()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect()
            }),
            core: state.core.map(|core| core.label()),
            ports: state.active_ports,
            rules: state.config.rules.clone(),
        }
    }
}

pub fn apply(state: &mut State, request: Request) -> (Reply, bool) {
    let update = match request {
        Request::Sync {
            applied_port,
            extension_version,
            scope,
        } => {
            if extension_version.as_deref() == Some(env!("CARGO_PKG_VERSION")) {
                state.reload_extension = false;
            }
            state.browser_scope = scope;
            let accepted = state.active_ports.is_some_and(|p| {
                applied_port.is_some_and(|v| [p.http, p.selected, p.except].contains(&v))
            });
            state.extension_seen = Some((std::time::Instant::now(), accepted));
            // A split policy needs the current rule order for local fail-closed routing.
            let default = match scope {
                BrowserScope::Selected => Some(Action::Direct),
                BrowserScope::Except => Some(Action::Vpn),
                _ => None,
            };
            return (
                Reply {
                    dashboard: None,
                    update_available: state
                        .updates
                        .ready
                        .as_ref()
                        .filter(|_| !state.updates.installing)
                        .map(|p| p.version.clone()),
                    client_version: Some(env!("CARGO_PKG_VERSION")),
                    can_reload: !state.desired && !state.updates.installing,
                    released: state.released,
                    use_proxy: state.config.settings.main_chrome
                        && state.desired
                        && state.proxy_ready,
                    error: None,
                    status: None,
                    server: None,
                    core: None,
                    ports: state.active_ports,
                    rules: if let Some(skip) = default.filter(|_| state.desired) {
                        state
                            .config
                            .rules
                            .iter()
                            .filter(|r| r.action != skip)
                            .cloned()
                            .collect()
                    } else {
                        vec![]
                    },
                },
                false,
            );
        }
        Request::Status {} => return (Reply::status(state), false),
        Request::AddDomain { domain } => {
            Rule::new(&domain, Match::Exact, Action::Vpn).map(|rule| {
                let mut rules = state.config.rules.clone();
                rules.retain(|r| {
                    r.action != Action::Vpn || r.matching != Match::Exact || r.domain != rule.domain
                });
                rules.insert(0, rule);
                rules
            })
        }
        Request::RemoveDomain { domain } => routing::normalize_domain(&domain).map(|domain| {
            state
                .config
                .rules
                .iter()
                .filter(|r| {
                    r.action != Action::Vpn || r.matching != Match::Exact || r.domain != domain
                })
                .cloned()
                .collect()
        }),
        Request::ReplaceRules { rules } => Ok(rules),
        _ => return (Reply::error("Требуется запущенный клиент"), false),
    };
    match update.and_then(|mut rules| routing::normalize_rules(&mut rules).map(|()| rules)) {
        Ok(rules) => {
            let changed = state.config.rules != rules;
            state.config.rules = rules;
            (Reply::status(state), changed)
        }
        Err(error) => (Reply::error(error.to_string()), false),
    }
}

#[cfg(windows)]
pub mod windows {
    use super::*;
    use crate::{config, failover::Command};
    use anyhow::{ensure, Result};
    use std::{
        io::{Read, Write},
        path::{Path, PathBuf},
        time::Duration,
    };
    use subtle::ConstantTimeEq;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
        sync::{mpsc, oneshot},
        task::JoinSet,
    };
    use uuid::Uuid;
    use zeroize::Zeroizing;

    const LIMIT: usize = 512 * 1024;
    const WAIT: Duration = Duration::from_secs(5);

    #[derive(Serialize, Deserialize)]
    struct Session {
        pipe: Uuid,
        token: Uuid,
    }

    impl Session {
        fn path(&self) -> String {
            format!(r"\\.\pipe\vless-chrome-client-{}", self.pipe.simple())
        }
    }

    #[derive(Serialize, Deserialize)]
    struct Envelope {
        token: Uuid,
        request: Request,
    }

    async fn read(input: &mut (impl AsyncReadExt + Unpin)) -> Result<Zeroizing<Vec<u8>>> {
        let len = input.read_u32_le().await? as usize;
        ensure!(len <= LIMIT, "Сообщение слишком большое");
        let mut bytes = Zeroizing::new(vec![0; len]);
        input.read_exact(&mut bytes).await?;
        Ok(bytes)
    }

    async fn write(output: &mut (impl AsyncWriteExt + Unpin), bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() <= LIMIT, "Сообщение слишком большое");
        output.write_u32_le(bytes.len() as u32).await?;
        output.write_all(bytes).await?;
        output.flush().await?;
        Ok(())
    }

    async fn handle(
        mut pipe: NamedPipeServer,
        token: Uuid,
        commands: mpsc::Sender<Command>,
    ) -> Result<()> {
        let message = read(&mut pipe).await?;
        let envelope: Envelope = serde_json::from_slice(&message)?;
        ensure!(
            bool::from(envelope.token.as_bytes().ct_eq(token.as_bytes())),
            "Доступ отклонён"
        );
        let (send, receive) = oneshot::channel();
        commands
            .send(Command::Native(envelope.request, send))
            .await?;
        let reply = receive.await?;
        write(&mut pipe, &serde_json::to_vec(&reply)?).await?;
        let _ = pipe.read_u8().await?;
        Ok(())
    }

    pub async fn serve(dir: PathBuf, commands: mpsc::Sender<Command>) -> Result<()> {
        let session = Session {
            pipe: Uuid::new_v4(),
            token: Uuid::new_v4(),
        };
        let name = session.path();
        let mut listener = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)?;
        let file = dir.join("native-session.dpapi");
        config::save_protected(&file, &Zeroizing::new(serde_json::to_vec(&session)?))?;
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                _ = commands.closed() => break,
                _ = tasks.join_next(), if !tasks.is_empty() => {},
                result = listener.connect() => {
                    result?;
                    let connected = listener;
                    listener = ServerOptions::new().reject_remote_clients(true).create(&name)?;
                    if tasks.len() < 8 {
                        let commands = commands.clone();
                        let token = session.token;
                        tasks.spawn(async move { let _ = tokio::time::timeout(WAIT, handle(connected, token, commands)).await; });
                    }
                }
            }
        }
        tasks.shutdown().await;
        let _ = std::fs::remove_file(file);
        Ok(())
    }

    async fn forward(dir: &Path, request: Request) -> Result<Vec<u8>> {
        use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
        let file = dir.join("native-session.dpapi");
        ensure!(
            std::fs::metadata(&file)?.len() <= 8192,
            "Неверные данные сеанса"
        );
        let bytes = Zeroizing::new(config::protect(&std::fs::read(file)?, false)?);
        let session: Session = serde_json::from_slice(&bytes)?;
        let mut pipe = ClientOptions::new()
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(session.path())?;
        let envelope = Zeroizing::new(serde_json::to_vec(&Envelope {
            token: session.token,
            request,
        })?);
        write(&mut pipe, &envelope).await?;
        let bytes = read(&mut pipe).await?;
        pipe.write_u8(0).await?;
        Ok(bytes.to_vec())
    }

    pub fn open_existing(dir: &Path) -> Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let bytes = rt.block_on(async {
            tokio::time::timeout(WAIT, forward(dir, Request::ShowClient {})).await
        })??;
        let value: serde_json::Value = serde_json::from_slice(&bytes)?;
        ensure!(value["error"].is_null(), "Окно клиента уже открыто");
        Ok(())
    }

    // Only an explicit panel request may start the companion. Heartbeats never
    // restart a stopped app. Never retry a state-changing message.
    async fn dashboard(dir: &Path) -> Result<Vec<u8>> {
        if let Ok(reply) = forward(dir, Request::Dashboard {}).await {
            return Ok(reply);
        }
        let exe = std::env::current_exe()?.with_file_name("vless-chrome-client.exe");
        let child = tokio::process::Command::new(exe)
            .arg("--background")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(error) => {
                let reason = crate::protocol::launch_error("vless-chrome-client.exe", &error);
                return Ok(serde_json::to_vec(&Reply::error(reason))?);
            }
        };
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Ok(reply) = forward(dir, Request::Dashboard {}).await {
                return Ok(reply);
            }
            if child.try_wait()?.is_some() {
                anyhow::bail!("Клиент завершился");
            }
        }
    }

    pub fn host() -> Result<()> {
        ensure!(
            std::env::args().nth(1) == Some(extension_origin()),
            "Неизвестный источник"
        );
        let mut input = std::io::stdin().lock();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let dir = config::data_dir()?;
        let mut output = std::io::stdout().lock();
        // Chrome holds this process for the lifetime of the service worker port.
        loop {
            let mut len = [0; 4];
            if input.read(&mut len[..1])? == 0 || crate::updates::replacing(&dir) {
                return Ok(());
            }
            input.read_exact(&mut len[1..])?;
            let len = u32::from_le_bytes(len) as usize;
            ensure!(len <= LIMIT, "Сообщение слишком большое");
            let mut bytes = Zeroizing::new(vec![0; len]);
            input.read_exact(&mut bytes)?;
            let request = serde_json::from_slice::<Request>(&bytes)?;
            let result = rt.block_on(async {
                if matches!(request, Request::Dashboard {}) {
                    tokio::time::timeout(Duration::from_secs(15), dashboard(&dir)).await
                } else {
                    tokio::time::timeout(WAIT, forward(&dir, request)).await
                }
            });
            let reply = match result {
                Ok(Ok(reply)) => reply,
                _ => serde_json::to_vec(&Reply::error("Откройте приложение Onyx VPN"))?,
            };
            output.write_all(&(reply.len() as u32).to_le_bytes())?;
            output.write_all(&reply)?;
            output.flush()?;
        }
    }

    #[cfg(test)]
    #[tokio::test]
    async fn native_pipe_round_trip_with_dpapi() {
        let dir = std::env::temp_dir().join(format!("vless-native-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let (commands, mut worker) = mpsc::channel(4);
        let io = tokio::spawn(serve(dir.clone(), commands));
        let result = tokio::time::timeout(WAIT, async {
            while !dir.join("native-session.dpapi").is_file() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let controller = tokio::spawn(async move {
                let Command::Native(request, response) = worker.recv().await.unwrap() else {
                    panic!("unexpected command")
                };
                let mut state = State::new(crate::model::Config::default());
                let (reply, changed) = apply(&mut state, request);
                assert!(changed);
                response.send(reply).ok().unwrap();
                // Keep the command receiver alive until the host acknowledges the reply.
                worker.recv().await
            });
            let bytes = forward(
                &dir,
                Request::AddDomain {
                    domain: "example.com".into(),
                },
            )
            .await
            .unwrap();
            let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(reply["rules"][0]["domain"], "example.com");
            controller.abort();
            io.await.unwrap().unwrap();
        })
        .await;
        std::fs::remove_dir_all(dir).ok();
        result.unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_chrome_ids_are_accepted() {
        assert!(valid_store_id("abcdefghijklmnopabcdefghijklmnop"));
        for bad in [
            "",
            "xyz",
            "abcdefghijklmnopabcdefghijklmnop/",
            "abcdefghijklmnopabcdefghijklmnoq",
        ] {
            assert!(!valid_store_id(bad));
        }
    }

    #[test]
    fn reload_hint_waits_for_the_running_extension_to_confirm_its_version() {
        let mut state = State::new(crate::model::Config::default());
        state.reload_extension = true;
        let old = serde_json::from_str(r#"{"command":"sync","applied_port":null}"#).unwrap();
        let reply = apply(&mut state, old).0;
        assert!(reply.can_reload && state.reload_extension);
        state.desired = true;
        let request = Request::Sync {
            applied_port: None,
            extension_version: reply.client_version.map(str::to_owned),
            scope: BrowserScope::Http,
        };
        assert!(!apply(&mut state, request).0.can_reload);
        assert!(!state.reload_extension);
    }

    #[test]
    fn sync_tracks_user_intent_across_failover_and_disconnect() {
        let mut state = State::new(crate::model::Config::default());
        let ports = Ports::default();
        state.proxy_ready = true;
        state.active_ports = Some(ports);
        state.desired = true;
        let sync = |s: &mut State, applied_port| {
            apply(
                s,
                Request::Sync {
                    applied_port,
                    extension_version: None,
                    scope: Default::default(),
                },
            )
            .0
        };
        assert!(!sync(&mut state, None).use_proxy);
        state.config.settings.main_chrome = true;
        let result = sync(&mut state, Some(ports.http));
        assert!(result.use_proxy && result.rules.is_empty() && result.server.is_none());
        assert_eq!(state.extension_status(), Some(true));
        state.desired = false;
        assert!(!sync(&mut state, None).use_proxy);
        assert_eq!(state.extension_status(), Some(false));
        state.extension_seen = Some((
            std::time::Instant::now() - std::time::Duration::from_secs(30),
            true,
        ));
        assert_eq!(state.extension_status(), None);
    }

    #[test]
    fn native_rules_validate_domains_and_reject_unknown_fields() {
        let mut state = State::new(crate::model::Config::default());
        let (reply, changed) = apply(
            &mut state,
            Request::AddDomain {
                domain: "Example.com.".into(),
            },
        );
        assert!(changed);
        assert_eq!(reply.rules[0].domain, "example.com");
        let (reply, changed) = apply(
            &mut state,
            Request::AddDomain {
                domain: "https://example.com".into(),
            },
        );
        assert!(!changed && reply.error.is_some());
        assert_eq!(state.config.rules.len(), 1);
        assert!(
            serde_json::from_str::<Request>(r#"{"command":"connect","executable":"other"}"#)
                .is_err()
        );
    }
}
