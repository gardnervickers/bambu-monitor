//! Owns the printer connections: one MQTT session per printer for status and
//! commands, plus a camera stream per printer while the popover is open.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, TlsConfiguration, Transport};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::config::{CameraKind, Config, PrinterConfig};
use crate::status::{self, PrinterStatus};
use crate::tls;

const RETRY: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub printers: Vec<PrinterStatus>,
    pub config_error: Option<String>,
    pub config_path: String,
    pub visible: bool,
}

#[derive(Clone, Serialize)]
struct CameraEvent {
    id: usize,
    /// "connecting", "live" or "error".
    state: &'static str,
    message: Option<String>,
}

#[derive(Clone, Serialize)]
struct FrameEvent {
    id: usize,
    jpeg: String,
}

struct Printer {
    config: PrinterConfig,
    status: PrinterStatus,
    report: Value,
    client: Option<AsyncClient>,
}

pub struct Hub {
    app: AppHandle,
    ffmpeg: String,
    config_path: PathBuf,
    config_error: Option<String>,
    printers: Mutex<Vec<Printer>>,
    cameras: Mutex<Vec<JoinHandle<()>>>,
}

impl Hub {
    pub fn new(app: AppHandle, config: Config, config_path: PathBuf, config_error: Option<String>) -> Arc<Self> {
        let ffmpeg = config.ffmpeg_path();
        let printers = config
            .printers
            .into_iter()
            .enumerate()
            .map(|(id, config)| Printer {
                status: PrinterStatus {
                    id,
                    name: config.name.clone(),
                    model: config.model.clone(),
                    connection: "connecting".into(),
                    ..Default::default()
                },
                config,
                report: json!({}),
                client: None,
            })
            .collect();
        Arc::new(Hub {
            app,
            ffmpeg,
            config_path,
            config_error,
            printers: Mutex::new(printers),
            cameras: Mutex::new(Vec::new()),
        })
    }

    pub fn start(self: &Arc<Self>) {
        for id in 0..self.printers.lock().unwrap().len() {
            let hub = self.clone();
            tauri::async_runtime::spawn(async move { hub.run_mqtt(id).await });
        }
    }

    pub fn config_path(&self) -> &PathBuf {
        &self.config_path
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            printers: self.printers.lock().unwrap().iter().map(|p| p.status.clone()).collect(),
            config_error: self.config_error.clone(),
            config_path: self.config_path.display().to_string(),
            visible: false,
        }
    }

    fn update(&self, id: usize, f: impl FnOnce(&mut Printer)) {
        let (status, all) = {
            let mut printers = self.printers.lock().unwrap();
            f(&mut printers[id]);
            (printers[id].status.clone(), printers.iter().map(|p| p.status.clone()).collect::<Vec<_>>())
        };
        if std::env::var_os("BAMBU_MONITOR_DEBUG").is_some() {
            eprintln!("{}", serde_json::to_string(&status).unwrap_or_default());
        }
        let _ = self.app.emit("status", status);
        self.update_tray_title(&all);
    }

    /// Shows the progress of active prints next to the menu bar icon.
    fn update_tray_title(&self, all: &[PrinterStatus]) {
        let parts: Vec<String> = all
            .iter()
            .filter(|s| s.connection == "online")
            .filter(|s| matches!(s.state.as_deref(), Some("RUNNING" | "PAUSE" | "PREPARE")))
            .map(|s| {
                let pct = s.percent.unwrap_or(0.0) as i64;
                if s.state.as_deref() == Some("PAUSE") { format!("❚❚ {pct}%") } else { format!("{pct}%") }
            })
            .collect();
        if let Some(tray) = self.app.tray_by_id("main") {
            let title = (!parts.is_empty()).then(|| parts.join("  "));
            let _ = tray.set_title(title);
        }
    }

    async fn run_mqtt(self: Arc<Self>, id: usize) {
        let config = self.printers.lock().unwrap()[id].config.clone();
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let mut opts = MqttOptions::new(format!("bambu-monitor-{nanos:x}-{id}"), &config.host, 8883);
        opts.set_credentials("bblp", &config.access_code);
        opts.set_keep_alive(Duration::from_secs(30));
        opts.set_max_packet_size(8 << 20, 64 << 10);
        opts.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(tls::client_config())));

        let (client, mut events) = AsyncClient::new(opts, 32);
        self.update(id, |p| p.client = Some(client.clone()));
        let report_topic = format!("device/{}/report", config.serial);
        let request_topic = format!("device/{}/request", config.serial);

        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    let _ = client.subscribe(&report_topic, QoS::AtMostOnce).await;
                    let pushall = json!({"pushing": {"sequence_id": "0", "command": "pushall"}});
                    let _ = client.publish(&request_topic, QoS::AtMostOnce, false, pushall.to_string()).await;
                    eprintln!("{}: connected", config.name);
                    self.update(id, |p| {
                        p.status.connection = "online".into();
                        p.status.connection_error = None;
                    });
                }
                Ok(Event::Incoming(Packet::Publish(msg))) => {
                    let Ok(mut doc) = serde_json::from_slice::<Value>(&msg.payload) else { continue };
                    let Some(print) = doc.get_mut("print").map(Value::take) else { continue };
                    self.update(id, |p| {
                        status::merge(&mut p.report, print);
                        status::apply(&mut p.status, &p.report);
                        p.status.connection = "online".into();
                    });
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("{}: mqtt error: {e}", config.name);
                    self.update(id, |p| {
                        p.status.connection = "offline".into();
                        p.status.connection_error = Some(e.to_string());
                    });
                    tokio::time::sleep(RETRY).await;
                }
            }
        }
    }

    pub async fn command(&self, id: usize, action: &str) -> Result<()> {
        let (client, serial) = {
            let printers = self.printers.lock().unwrap();
            let p = printers.get(id).ok_or_else(|| anyhow!("unknown printer"))?;
            (p.client.clone().ok_or_else(|| anyhow!("not connected"))?, p.config.serial.clone())
        };
        let payload = match action {
            "pause" | "resume" | "stop" => {
                json!({"print": {"sequence_id": "0", "command": action, "param": ""}})
            }
            "light_on" | "light_off" => json!({"system": {
                "sequence_id": "0",
                "command": "ledctrl",
                "led_node": "chamber_light",
                "led_mode": if action == "light_on" { "on" } else { "off" },
                "led_on_time": 500,
                "led_off_time": 500,
                "loop_times": 0,
                "interval_time": 0,
            }}),
            _ => bail!("unknown action {action}"),
        };
        client
            .publish(format!("device/{serial}/request"), QoS::AtMostOnce, false, payload.to_string())
            .await?;
        Ok(())
    }

    /// Streams every printer's camera, or stops them all. Streaming them all
    /// while the popover is open makes switching tabs instant.
    pub fn set_streaming(self: &Arc<Self>, on: bool) {
        let mut cameras = self.cameras.lock().unwrap();
        if !on {
            for task in cameras.drain(..) {
                task.abort();
            }
            return;
        }
        if !cameras.is_empty() {
            return;
        }
        let configs: Vec<_> = self.printers.lock().unwrap().iter().map(|p| p.config.clone()).collect();
        *cameras = configs.into_iter().enumerate().map(|(id, config)| self.spawn_camera(id, config)).collect();
    }

    fn spawn_camera(self: &Arc<Self>, id: usize, config: PrinterConfig) -> JoinHandle<()> {
        let hub = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                hub.camera_event(id, "connecting", None);
                let result = match config.camera_kind() {
                    CameraKind::Jpeg => hub.stream_jpeg(id, &config).await,
                    CameraKind::Rtsps => hub.stream_rtsps(id, &config).await,
                };
                if let Err(e) = result {
                    eprintln!("{}: camera error: {e:#}", config.name);
                    hub.camera_event(id, "error", Some(format!("{e:#}")));
                }
                tokio::time::sleep(RETRY).await;
            }
        })
    }

    fn camera_event(&self, id: usize, state: &'static str, message: Option<String>) {
        let _ = self.app.emit("camera", CameraEvent { id, state, message });
    }

    fn frame(&self, id: usize, jpeg: &[u8], first: &mut bool) {
        if std::mem::take(first) {
            eprintln!("camera {id}: first frame, {} bytes", jpeg.len());
            self.camera_event(id, "live", None);
        }
        let jpeg = base64::engine::general_purpose::STANDARD.encode(jpeg);
        let _ = self.app.emit("frame", FrameEvent { id, jpeg });
    }

    /// P1/A1 cameras: an 80-byte auth packet, then 16-byte headers each
    /// followed by one JPEG frame.
    async fn stream_jpeg(&self, id: usize, config: &PrinterConfig) -> Result<()> {
        let tcp = timeout(READ_TIMEOUT, TcpStream::connect((config.host.as_str(), 6000)))
            .await
            .context("camera connect timed out")??;
        let name = rustls::pki_types::ServerName::try_from(config.host.clone())?;
        let mut stream = tokio_rustls::TlsConnector::from(tls::client_config()).connect(name, tcp).await?;

        let mut auth = Vec::with_capacity(80);
        auth.extend(0x40u32.to_le_bytes());
        auth.extend(0x3000u32.to_le_bytes());
        auth.extend([0u8; 8]);
        for field in ["bblp", config.access_code.as_str()] {
            let mut buf = [0u8; 32];
            let bytes = field.as_bytes();
            buf[..bytes.len().min(32)].copy_from_slice(&bytes[..bytes.len().min(32)]);
            auth.extend(buf);
        }
        stream.write_all(&auth).await?;
        stream.flush().await?;

        let mut first = true;
        let mut header = [0u8; 16];
        let mut payload = Vec::new();
        loop {
            timeout(READ_TIMEOUT, stream.read_exact(&mut header))
                .await
                .context("camera stopped sending frames (check the access code)")??;
            let size = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if size == 0 || size > 16 << 20 {
                bail!("unexpected camera frame size {size}");
            }
            payload.resize(size, 0);
            timeout(READ_TIMEOUT, stream.read_exact(&mut payload)).await.context("camera timed out")??;
            if payload.starts_with(&[0xFF, 0xD8]) {
                self.frame(id, &payload, &mut first);
            }
        }
    }

    /// X1/H2 cameras: RTSPS, decoded by ffmpeg into a stream of JPEGs.
    async fn stream_rtsps(&self, id: usize, config: &PrinterConfig) -> Result<()> {
        let url = format!("rtsps://bblp:{}@{}:322/streaming/live/1", config.access_code, config.host);
        // Printers present a self-signed certificate, and ffmpeg 8+ verifies
        // TLS peers by default, so verification must be switched off.
        let mut child = tokio::process::Command::new(&self.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-tls_verify", "0", "-rtsp_transport", "tcp", "-i"])
            .arg(&url)
            .args(["-an", "-vf", "fps=10,scale=1280:-2", "-c:v", "mjpeg", "-q:v", "5", "-f", "image2pipe", "-"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {} (install ffmpeg or set `ffmpeg` in the config)", self.ffmpeg))?;

        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let stderr_task = tokio::spawn(async move {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s).await;
            s
        });

        let mut first = true;
        let mut buf = Vec::with_capacity(1 << 20);
        let mut chunk = vec![0u8; 256 << 10];
        loop {
            let n = match timeout(READ_TIMEOUT, stdout.read(&mut chunk)).await {
                Ok(r) => r?,
                Err(_) => bail!("camera stopped sending frames"),
            };
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            // MJPEG byte-stuffs 0xFF in entropy data, so FFD9 only marks an image end.
            while let Some(end) = buf.windows(2).position(|w| w == [0xFF, 0xD9]) {
                let frame: Vec<u8> = buf.drain(..end + 2).collect();
                if let Some(start) = frame.windows(2).position(|w| w == [0xFF, 0xD8]) {
                    self.frame(id, &frame[start..], &mut first);
                }
            }
        }
        let _ = child.wait().await;
        let err = stderr_task.await.unwrap_or_default();
        if err.contains("Connection refused") {
            bail!("camera is off. Turn on LAN Only Liveview in the printer's network settings.");
        }
        // ffmpeg's last line is a generic "Error opening input files: ...";
        // the line naming the cause comes earlier.
        let last = err
            .lines()
            .find(|l| !l.starts_with("Error opening input"))
            .or_else(|| err.lines().last())
            .unwrap_or("ffmpeg exited")
            .replace(&config.access_code, "****");
        Err(anyhow!(last))
    }
}
