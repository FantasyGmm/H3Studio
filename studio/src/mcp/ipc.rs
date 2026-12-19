use super::{dispatch, Res, Studio, Value, MAX};
use serde_json::json;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};

const MARKER: &str = "mcp.session";
const DISABLED: &str = "请启动同一目录的 H3 Studio，并在设置中启用 MCP 控制";
#[cfg(windows)]
fn address(_: &Path, session: &str) -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\H3Studio-{session}"))
}
#[cfg(unix)]
fn address(data: &Path, session: &str) -> PathBuf {
    data.join(format!("{session}.sock"))
}
fn session(data: &Path) -> io::Result<String> {
    let token = fs::read_to_string(data.join(MARKER))?;
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(token)
}
async fn receive(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Value> {
    let len = stream.read_u32().await? as usize;
    if len > MAX as usize {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}
async fn send(stream: &mut (impl AsyncWrite + Unpin), msg: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(msg)?;
    if bytes.len() as u64 > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await
}
pub(super) async fn call(data: &Path, msg: Value) -> Res<Value> {
    let name = address(data, &session(data).map_err(|_| DISABLED)?);
    let seconds = if msg["name"] == "h3_status" { 150 } else { 15 };
    let response = timeout(Duration::from_secs(seconds), async {
        #[cfg(windows)]
        let mut pipe = ClientOptions::new().open(&name)?;
        #[cfg(unix)]
        let mut pipe = UnixStream::connect(&name).await?;
        send(&mut pipe, &msg).await?;
        receive(&mut pipe).await
    })
    .await
    .map_err(|_| "Studio 响应超时，请先检查队列再重试")?
    .map_err(|e| format!("{DISABLED} · {e}"))?;
    serde_json::from_value(response).map_err(|e| e.to_string())?
}
async fn serve(mut pipe: impl AsyncRead + AsyncWrite + Unpin, st: Arc<Studio>) {
    let Ok(Ok(msg)) = timeout(Duration::from_secs(2), receive(&mut pipe)).await else {
        return;
    };
    let result = tokio::task::spawn_blocking(move || dispatch(&st, msg))
        .await
        .unwrap_or_else(|_| Err("处理请求失败".into()));
    let _ = timeout(Duration::from_secs(2), send(&mut pipe, &json!(result))).await;
}
struct Listener {
    task: tokio::task::JoinHandle<()>,
    #[cfg(unix)]
    socket: PathBuf,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
        #[cfg(unix)]
        let _ = fs::remove_file(&self.socket);
    }
}
#[derive(Default)]
pub struct Control(Mutex<Option<Listener>>);
impl Control {
    pub fn restore(&self, st: &Arc<Studio>) {
        if session(&st.data).is_ok() {
            #[cfg(unix)]
            if let Ok(old) = session(&st.data) {
                let _ = fs::remove_file(address(&st.data, &old));
            }
            if let Err(e) = self.set(st, true) {
                st.lock().warning = format!("MCP 启动失败 · {e}")
            }
        }
    }
    fn set(&self, st: &Arc<Studio>, enabled: bool) -> Res<()> {
        let mut guard = self.0.lock().unwrap();
        let file = st.data.join(MARKER);
        if !enabled {
            guard.take();
            match fs::remove_file(&file) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e.to_string()),
            }
        }
        if guard.as_ref().is_some_and(|l| !l.task.is_finished()) {
            return Ok(());
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let token = format!("{:032x}", u128::from_ne_bytes(bytes));
        let socket = address(&st.data, &token);
        let studio = st.clone();
        #[cfg(windows)]
        let mut server = ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(true)
            .create(&socket)
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let server = {
            use std::os::unix::fs::PermissionsExt;
            let s = UnixListener::bind(&socket).map_err(|e| e.to_string())?;
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
            s
        };
        let task = tokio::spawn(async move {
            loop {
                #[cfg(windows)]
                let pipe = {
                    if server.connect().await.is_err() {
                        break;
                    }
                    let Ok(next) = ServerOptions::new()
                        .reject_remote_clients(true)
                        .create(&socket)
                    else {
                        break;
                    };
                    std::mem::replace(&mut server, next)
                };
                #[cfg(unix)]
                let Ok((pipe, _)) = server.accept().await
                else {
                    break;
                };
                serve(pipe, studio.clone()).await;
            }
        });
        let listener = Listener {
            task,
            #[cfg(unix)]
            socket,
        };
        let tmp = st.data.join("mcp.tmp");
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut f, token.as_bytes()).map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(tmp, file).map_err(|e| e.to_string())?;
        *guard = Some(listener);
        Ok(())
    }
}
#[tauri::command]
pub async fn set_mcp(
    studio: crate::Shared<'_>,
    control: tauri::State<'_, Control>,
    enabled: bool,
) -> Res<()> {
    control.set(studio.inner(), enabled)
}
#[tauri::command]
pub fn mcp_settings(control: tauri::State<'_, Control>) -> Value {
    json!({"enabled":control.0.lock().unwrap().as_ref().is_some_and(|l|!l.task.is_finished()),
        "config":{"mcpServers":{"h3-studio":{"command":std::env::current_exe().ok(),"args":["--mcp"]}}}})
}
