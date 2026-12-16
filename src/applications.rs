use crate::proxy::Ports;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Method {
    #[default]
    EnvironmentHttp,
    EnvironmentSocks,
    ArgumentHttp,
    ArgumentSocks,
    Manual,
}

impl Method {
    pub const ALL: [Self; 5] = [
        Self::EnvironmentHttp,
        Self::EnvironmentSocks,
        Self::ArgumentHttp,
        Self::ArgumentSocks,
        Self::Manual,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::EnvironmentHttp => "HTTP через переменные окружения",
            Self::EnvironmentSocks => "SOCKS5 через переменные окружения",
            Self::ArgumentHttp => "HTTP через аргументы",
            Self::ArgumentSocks => "SOCKS5 через аргументы",
            Self::Manual => "Настройка прокси в приложении",
        }
    }

    pub(crate) fn socks(self) -> bool {
        matches!(self, Self::EnvironmentSocks | Self::ArgumentSocks)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Scope {
    #[default]
    All,
    Selected,
    Except,
}

impl Scope {
    pub const ALL: [Self; 3] = [Self::All, Self::Selected, Self::Except];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Все сайты",
            Self::Selected => "Только выбранные сайты",
            Self::Except => "Все сайты, кроме исключений",
        }
    }
    pub(crate) fn port(self, ports: Ports) -> u16 {
        match self {
            Self::All => ports.http,
            Self::Selected => ports.selected,
            Self::Except => ports.except,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Application {
    pub id: Uuid,
    pub name: String,
    pub executable: String,
    pub args: String,
    pub method: Method,
    pub scope: Scope,
}

impl Default for Application {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            executable: String::new(),
            args: String::new(),
            method: Method::default(),
            scope: Scope::default(),
        }
    }
}

impl Application {
    pub fn proxy_url(&self, ports: Ports) -> String {
        match self.method {
            Method::EnvironmentSocks => format!("socks5h://127.0.0.1:{}", ports.socks),
            Method::ArgumentSocks => format!("socks5://127.0.0.1:{}", ports.socks),
            _ => format!("http://127.0.0.1:{}", self.scope.port(ports)),
        }
    }

    pub fn selectable_scope(&self) -> bool {
        !self.method.socks() && self.method != Method::Manual
    }

    fn configure(&self, command: &mut Command, ports: Ports) -> Result<()> {
        let proxy = self.proxy_url(ports);
        let lines = self.args.lines().collect::<Vec<_>>();
        match self.method {
            Method::ArgumentHttp | Method::ArgumentSocks => {
                ensure!(
                    lines.iter().any(|arg| arg.contains("{proxy}")),
                    "Укажите {{proxy}} в аргументах запуска"
                );
                command.args(lines.into_iter().map(|arg| arg.replace("{proxy}", &proxy)));
            }
            Method::EnvironmentHttp | Method::EnvironmentSocks => {
                command.args(lines);
                for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
                    if key == "NO_PROXY" {
                        command.env_remove(key).env_remove(key.to_ascii_lowercase());
                    } else {
                        command
                            .env(key, &proxy)
                            .env(key.to_ascii_lowercase(), &proxy);
                    }
                }
            }
            Method::Manual => {
                command.args(lines);
            }
        }
        Ok(())
    }

    pub fn launch(&self, ports: Ports) -> Result<()> {
        ensure!(cfg!(windows), "Запуск EXE доступен в Windows");
        let path = Path::new(&self.executable);
        ensure!(
            path.is_absolute()
                && path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
            "Укажите полный путь к существующему EXE"
        );
        let mut command = Command::new(path);
        self.configure(&mut command, ports)?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
            .spawn()
            .map_err(|_| anyhow::anyhow!("Приложение не запущено"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_passed_individually_without_shell() {
        let app = Application {
            args: "--proxy-server={proxy}\nargument with spaces".into(),
            scope: Scope::Selected,
            method: Method::ArgumentHttp,
            ..Application::default()
        };
        let mut command = Command::new("example");
        app.configure(&mut command, Ports::default()).unwrap();
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "--proxy-server=http://127.0.0.1:10810",
                "argument with spaces"
            ]
        );
    }
}
