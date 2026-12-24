use anyhow::{bail, Context, Result};
use logstream_core::{DeviceId, DeviceInfo, DeviceTransport};
use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
#[cfg(feature = "mock-device")]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(feature = "mock-device")]
use std::thread;
#[cfg(feature = "mock-device")]
use std::time::{Duration, Instant};

pub type CancelFn = Box<dyn FnOnce() + Send>;
pub type CancelSlot = Arc<Mutex<Option<CancelFn>>>;

/// Opened device stream paired with an immediate cancellation handle.
/// Calling `cancel()` wakes/terminates blocking readers (such as child stdout or paused mock)
/// immediately so capture threads never leak on device switch or shutdown.
pub struct OpenedStream {
    pub reader: Box<dyn Read + Send>,
    cancel_fn: Option<CancelFn>,
}

impl OpenedStream {
    pub fn new(reader: Box<dyn Read + Send>, cancel_fn: impl FnOnce() + Send + 'static) -> Self {
        Self {
            reader,
            cancel_fn: Some(Box::new(cancel_fn)),
        }
    }

    pub fn cancel(&mut self) {
        if let Some(f) = self.cancel_fn.take() {
            f();
        }
    }

    pub fn into_parts(mut self) -> (Box<dyn Read + Send>, Option<CancelFn>) {
        (self.reader, self.cancel_fn.take())
    }
}

/// Unified device discovery & byte-stream provider interface.
pub trait DeviceProvider: Send + Sync {
    /// Returns currently online devices managed by this provider.
    fn poll_devices(&self) -> Vec<DeviceInfo>;
    /// Opens a cancellable readable byte stream for `device_id`.
    fn open_stream(&self, device_id: &DeviceId, stop_flag: Arc<AtomicBool>)
        -> Result<OpenedStream>;
}

#[cfg(feature = "mock-device")]
/// Shared runtime controls for the built-in high-frequency mock generator.
#[derive(Debug)]
pub struct MockControls {
    lines_per_sec: AtomicU64,
    paused: AtomicBool,
    burst_remaining: AtomicU64,
}

#[cfg(feature = "mock-device")]
impl Default for MockControls {
    fn default() -> Self {
        Self::new(5_000)
    }
}

#[cfg(feature = "mock-device")]
impl MockControls {
    pub fn new(initial_rate: u64) -> Self {
        Self {
            lines_per_sec: AtomicU64::new(initial_rate),
            paused: AtomicBool::new(false),
            burst_remaining: AtomicU64::new(0),
        }
    }

    pub fn set_rate(&self, rate: u64) {
        self.lines_per_sec.store(rate, Ordering::Relaxed);
    }

    pub fn rate(&self) -> u64 {
        self.lines_per_sec.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn trigger_burst(&self, extra_lines: u64) {
        self.burst_remaining
            .fetch_add(extra_lines, Ordering::Relaxed);
    }
}

#[cfg(feature = "mock-device")]
/// Built-in high-frequency synthetic log generator (100 / 5k / 20k / 50k lines/s + Burst).
pub struct MockHighFreqProvider {
    pub controls: Arc<MockControls>,
}

#[cfg(feature = "mock-device")]
impl MockHighFreqProvider {
    pub const DEVICE_ID: &'static str = "mock://high-freq-sim";

    pub fn new(controls: Arc<MockControls>) -> Self {
        Self { controls }
    }
}

#[cfg(feature = "mock-device")]
impl DeviceProvider for MockHighFreqProvider {
    fn poll_devices(&self) -> Vec<DeviceInfo> {
        vec![DeviceInfo {
            id: DeviceId(Self::DEVICE_ID.to_string()),
            display_name: "Mock High-Freq Generator".to_string(),
            transport: DeviceTransport::MockGenerator,
            online: true,
        }]
    }

    fn open_stream(
        &self,
        device_id: &DeviceId,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<OpenedStream> {
        if device_id.0 != Self::DEVICE_ID {
            bail!("unknown mock device: {}", device_id.0);
        }
        let stop_cancel = Arc::clone(&stop_flag);
        Ok(OpenedStream::new(
            Box::new(MockLogReader::new(Arc::clone(&self.controls), stop_flag)),
            move || stop_cancel.store(true, Ordering::Relaxed),
        ))
    }
}

#[cfg(feature = "mock-device")]
struct MockLogReader {
    controls: Arc<MockControls>,
    stop_flag: Arc<AtomicBool>,
    seq: u64,
    buffer: Vec<u8>,
    cursor: usize,
    last_tick: Instant,
    credit: f64,
}

#[cfg(feature = "mock-device")]
impl MockLogReader {
    fn new(controls: Arc<MockControls>, stop_flag: Arc<AtomicBool>) -> Self {
        Self {
            controls,
            stop_flag,
            seq: 0,
            buffer: Vec::with_capacity(64 * 1024),
            cursor: 0,
            last_tick: Instant::now(),
            credit: 0.0,
        }
    }

    fn format_next_line(&mut self) {
        use std::io::Write;
        const MODULES: &[&str] = &[
            "gateway.http",
            "auth.jwt",
            "storage.zstd",
            "engine.ring",
            "net.grpc",
            "device.adb",
            "scheduler.pool",
            "ui.viewport",
        ];
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);

        let module = MODULES[(seq as usize) % MODULES.len()];
        let req_bucket = (seq / 3) % 64;
        let latency_ms = (seq.wrapping_mul(37) % 240) + 1;
        let level = match seq % 29 {
            0 => "ERROR",
            1 | 7 | 13 => "WARN",
            _ => "INFO",
        };
        let status = if level == "ERROR" {
            503
        } else if level == "WARN" {
            429
        } else {
            200
        };
        let out = &mut self.buffer;

        if seq.is_multiple_of(41) {
            let _ = writeln!(
                out,
                "2026-12-22T12:{:02}:{:02}.{:03}Z {level} [{module}] req_id=req_{req_bucket:04x} latency_ms={latency_ms} status={status} uid=u_{:04} detail=\"连接上游节点超时并触发自动重试: upstream=10.24.0.{}:8443 retry=2/3 circuit_breaker=half_open payload={{\\\"seq\\\":{seq},\\\"region\\\":\\\"us-east-1\\\",\\\"trace\\\":\\\"tr-{:08x}\\\"}}\"",
                (seq / 60000) % 60,
                (seq / 1000) % 60,
                seq % 1000,
                seq % 9999,
                (seq % 250) + 1,
                seq.wrapping_mul(2654435761)
            );
        } else {
            let _ = writeln!(
                out,
                "2026-12-22T12:{:02}:{:02}.{:03}Z {level} [{module}] req_id=req_{req_bucket:04x} latency_ms={latency_ms} status={status} uid=u_{:04} msg=\"processed stream batch #{seq}\"",
                (seq / 60000) % 60,
                (seq / 1000) % 60,
                seq % 1000,
                seq % 9999
            );
        }
    }
}

#[cfg(feature = "mock-device")]
impl Read for MockLogReader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if self.stop_flag.load(Ordering::Relaxed) {
            return Ok(0);
        }
        if self.cursor < self.buffer.len() {
            let n = (self.buffer.len() - self.cursor).min(dst.len());
            dst[..n].copy_from_slice(&self.buffer[self.cursor..self.cursor + n]);
            self.cursor += n;
            return Ok(n);
        }

        self.buffer.clear();
        self.cursor = 0;

        loop {
            if self.stop_flag.load(Ordering::Relaxed) {
                return Ok(0);
            }

            let burst = self.controls.burst_remaining.swap(0, Ordering::Relaxed);
            if burst > 0 {
                let to_gen = burst.min(512);
                if burst > to_gen {
                    self.controls
                        .burst_remaining
                        .fetch_add(burst - to_gen, Ordering::Relaxed);
                }
                for _ in 0..to_gen {
                    self.format_next_line();
                }
                break;
            }

            if self.controls.is_paused() {
                self.last_tick = Instant::now();
                self.credit = 0.0;
                thread::sleep(Duration::from_millis(10));
                continue;
            }

            let rate = self.controls.rate();
            if rate == 0 {
                self.last_tick = Instant::now();
                thread::sleep(Duration::from_millis(10));
                continue;
            }

            let now = Instant::now();
            let dt = now.duration_since(self.last_tick).as_secs_f64();
            self.last_tick = now;
            self.credit = (self.credit + dt * rate as f64).min(rate.max(512) as f64);

            let count = (self.credit.floor() as u64).min(512);
            if count > 0 {
                self.credit -= count as f64;
                for _ in 0..count {
                    self.format_next_line();
                }
                break;
            }

            thread::sleep(Duration::from_millis(4));
        }

        let n = self.buffer.len().min(dst.len());
        dst[..n].copy_from_slice(&self.buffer[..n]);
        self.cursor = n;
        Ok(n)
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[inline]
fn configure_no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Real OS process stdout stream provider (local shell streams, `adb logcat`, `hdc hilog`, Serial).
pub struct CommandStreamProvider {
    presets: Vec<(DeviceInfo, String, Vec<String>)>,
}

impl CommandStreamProvider {
    pub fn with_default_presets() -> Self {
        let mut presets = Vec::new();

        #[cfg(unix)]
        {
            presets.push((
                DeviceInfo {
                    id: DeviceId("proc://system-heartbeat".to_string()),
                    display_name: "Local Process Stream (sh)".to_string(),
                    transport: DeviceTransport::ProcessStream,
                    online: true,
                },
                "sh".to_string(),
                vec![
                    "-c".to_string(),
                    "i=0; while true; do i=$((i+1)); echo \"$(date -u +%Y-%m-%dT%H:%M:%SZ) INFO [proc.stream] req_id=proc_$((i%16)) latency_ms=$((i%45+1)) status=200 seq=$i host=$(hostname)\"; sleep 0.25; done".to_string(),
                ],
            ));
        }
        #[cfg(windows)]
        {
            presets.push((
                DeviceInfo {
                    id: DeviceId("proc://system-heartbeat".to_string()),
                    display_name: "Local Process Stream (cmd)".to_string(),
                    transport: DeviceTransport::ProcessStream,
                    online: true,
                },
                "cmd".to_string(),
                vec![
                    "/C".to_string(),
                    "for /L %i in (1,1,1000000) do @(echo INFO [proc.stream] req_id=proc_%i status=200 & ping -n 2 127.0.0.1 >nul)".to_string(),
                ],
            ));
        }

        Self { presets }
    }

    pub fn add_command(
        &mut self,
        id: impl Into<String>,
        display_name: impl Into<String>,
        transport: DeviceTransport,
        program: impl Into<String>,
        args: Vec<String>,
    ) {
        self.presets.push((
            DeviceInfo {
                id: DeviceId(id.into()),
                display_name: display_name.into(),
                transport,
                online: true,
            },
            program.into(),
            args,
        ));
    }

    fn discover_adb_devices(&self) -> Vec<DeviceInfo> {
        let Ok(out) = configure_no_window(Command::new("adb").arg("devices")).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        stdout
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let serial = parts.next()?;
                let status = parts.next()?;
                if status == "device" {
                    Some(DeviceInfo {
                        id: DeviceId(format!("adb://{serial}")),
                        display_name: format!("ADB {serial}"),
                        transport: DeviceTransport::Adb,
                        online: true,
                    })
                } else {
                    None
                }
            })
            .collect()
    }

    fn discover_hdc_devices(&self) -> Vec<DeviceInfo> {
        let Ok(out) = configure_no_window(Command::new("hdc").args(["list", "targets"])).output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != "[Empty]")
            .map(|target| DeviceInfo {
                id: DeviceId(format!("hdc://{target}")),
                display_name: format!("HDC {target}"),
                transport: DeviceTransport::Hdc,
                online: true,
            })
            .collect()
    }

    fn discover_serial_devices(&self) -> Vec<DeviceInfo> {
        #[cfg(unix)]
        {
            let Ok(entries) = std::fs::read_dir("/dev") else {
                return Vec::new();
            };
            let mut ports = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("ttyUSB")
                    || name.starts_with("ttyACM")
                    || name.starts_with("cu.usb")
                {
                    let full = format!("/dev/{name}");
                    ports.push(DeviceInfo {
                        id: DeviceId(format!("serial://{full}")),
                        display_name: format!("Serial {name}"),
                        transport: DeviceTransport::Serial,
                        online: true,
                    });
                }
            }
            ports
        }
        #[cfg(not(unix))]
        {
            Vec::new()
        }
    }

    fn spawn_cancellable_child(program: &str, args: &[&str]) -> Result<OpenedStream> {
        let mut cmd = Command::new(program);
        configure_no_window(&mut cmd);
        let mut child = cmd
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to spawn `{program}`"))?;
        let stdout = child.stdout.take().context("child stdout unavailable")?;
        let shared_child = Arc::new(Mutex::new(Some(child)));
        let kill_child = Arc::clone(&shared_child);

        Ok(OpenedStream::new(
            Box::new(ChildStdoutReader {
                child: shared_child,
                stdout,
            }),
            move || {
                if let Ok(mut guard) = kill_child.lock() {
                    if let Some(mut c) = guard.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
            },
        ))
    }
}

struct ChildStdoutReader {
    child: Arc<Mutex<Option<Child>>>,
    stdout: std::process::ChildStdout,
}

impl Read for ChildStdoutReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stdout.read(buf)
    }
}

impl Drop for ChildStdoutReader {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

impl DeviceProvider for CommandStreamProvider {
    fn poll_devices(&self) -> Vec<DeviceInfo> {
        let mut out: Vec<DeviceInfo> = self.presets.iter().map(|(d, _, _)| d.clone()).collect();
        out.extend(self.discover_adb_devices());
        out.extend(self.discover_hdc_devices());
        out.extend(self.discover_serial_devices());
        out
    }

    fn open_stream(
        &self,
        device_id: &DeviceId,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<OpenedStream> {
        if let Some(target) = device_id.0.strip_prefix("hdc://") {
            return Self::spawn_cancellable_child("hdc", &["-t", target, "hilog"]);
        }

        if let Some(port_path) = device_id.0.strip_prefix("serial://") {
            let file = std::fs::File::open(port_path)
                .with_context(|| format!("failed to open serial port {port_path}"))?;
            return Ok(OpenedStream::new(Box::new(file), move || {
                stop_flag.store(true, Ordering::Relaxed);
            }));
        }

        if let Some(serial) = device_id.0.strip_prefix("adb://") {
            return Self::spawn_cancellable_child(
                "adb",
                &["-s", serial, "logcat", "-v", "threadtime"],
            );
        }

        if let Some((_, prog, args)) = self.presets.iter().find(|(d, _, _)| d.id == *device_id) {
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            return Self::spawn_cancellable_child(prog, &arg_refs);
        }

        bail!("unknown command stream device: {}", device_id.0)
    }
}

/// Aggregates multiple `DeviceProvider` implementations under a single interface.
pub struct CompositeDeviceProvider {
    providers: Vec<Arc<dyn DeviceProvider>>,
}

impl CompositeDeviceProvider {
    pub fn new(providers: Vec<Arc<dyn DeviceProvider>>) -> Self {
        Self { providers }
    }
}

impl DeviceProvider for CompositeDeviceProvider {
    fn poll_devices(&self) -> Vec<DeviceInfo> {
        let mut all = Vec::new();
        for p in &self.providers {
            all.extend(p.poll_devices());
        }
        all
    }

    fn open_stream(
        &self,
        device_id: &DeviceId,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<OpenedStream> {
        for p in &self.providers {
            if let Ok(stream) = p.open_stream(device_id, Arc::clone(&stop_flag)) {
                return Ok(stream);
            }
        }
        bail!("no provider handles device {}", device_id.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn command_stream_provider_reads_real_process_stdout() {
        let mut provider = CommandStreamProvider { presets: vec![] };
        provider.add_command(
            "proc://test-echo",
            "Test Echo",
            DeviceTransport::ProcessStream,
            "sh",
            vec![
                "-c".into(),
                "echo 'INFO [test] line1'; echo 'ERROR [test] line2'".into(),
            ],
        );

        let stream = provider
            .open_stream(
                &DeviceId("proc://test-echo".into()),
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
        let reader = BufReader::new(stream.reader);
        let lines: Vec<String> = reader.lines().map(|l| l.unwrap()).collect();
        assert_eq!(lines, vec!["INFO [test] line1", "ERROR [test] line2"]);
    }
}
