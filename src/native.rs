use crate::{
    model::State,
    proxy::Ports,
    routing::{self, Action, Match, Rule},
};
use serde::{Deserialize, Serialize};

pub const HOST: &str = "com.radiovanya.vless_client";
pub const EXTENSION_ORIGIN: &str = "chrome-extension://bmpdgpekoecdllipaagnmnmgipmfpphk/";

#[derive(Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    AddDomain { domain: String },
    RemoveDomain { domain: String },
    ReplaceRules { rules: Vec<Rule> },
}

#[derive(Serialize)]
pub struct Reply {
    pub error: Option<String>,
    pub status: Option<String>,
    pub server: Option<String>,
    pub core: Option<&'static str>,
    pub ports: Option<Ports>,
    pub rules: Vec<Rule>,
}

impl Reply {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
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
            .servers
            .iter()
            .find(|s| Some(s.id) == state.current);
        Self {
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
        Request::Status => return (Reply::status(state), false),
        Request::AddDomain { domain } => {
            Rule::new(&domain, Match::Exact, Action::Vpn).map(|rule| {
                let mut rules = state.config.rules.clone();
                rules.retain(|r| r.matching != Match::Exact || r.domain != rule.domain);
                rules.insert(0, rule);
                rules
            })
        }
        Request::RemoveDomain { domain } => routing::normalize_domain(&domain).map(|domain| {
            state
                .config
                .rules
                .iter()
                .filter(|r| r.matching != Match::Exact || r.domain != domain)
                .cloned()
                .collect()
        }),
        Request::ReplaceRules { rules } => Ok(rules),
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

    pub fn host() -> Result<()> {
        ensure!(
            std::env::args().nth(1).as_deref() == Some(EXTENSION_ORIGIN),
            "Неизвестный источник"
        );
        let mut input = std::io::stdin().lock();
        let mut len = [0; 4];
        input.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        ensure!(len <= LIMIT, "Сообщение слишком большое");
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes)?;
        let request = serde_json::from_slice::<Request>(&bytes)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let dir = config::data_dir()?;
        let result =
            rt.block_on(async { tokio::time::timeout(WAIT, forward(&dir, request)).await });
        let reply = match result {
            Ok(Ok(reply)) => reply,
            _ => serde_json::to_vec(&Reply::error("Откройте приложение VLESS Chrome Client"))?,
        };
        let mut output = std::io::stdout().lock();
        output.write_all(&(reply.len() as u32).to_le_bytes())?;
        output.write_all(&reply)?;
        output.flush()?;
        Ok(())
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
    fn native_messages_only_change_routing_and_return_labels() {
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
        assert!(serde_json::from_str::<Request>(r#"{"command":"connect"}"#).is_err());
    }
}
