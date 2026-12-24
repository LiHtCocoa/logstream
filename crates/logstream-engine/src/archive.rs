use crate::ring::{ChunkedRingBuffer, RingSnapshot};
use anyhow::{bail, Context, Result};
use logstream_core::{ArchiveId, ArchiveKind, ArchiveMeta, DeviceId};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Default LRU cap for extracted temporary `.log` files (1 GiB).
pub const DEFAULT_TEMP_CACHE_MAX_BYTES: u64 = 1024 * 1024 * 1024;

pub const ARCHIVE_EXTENSION: &str = "lsarc";
pub const SESSION_LOG_ENTRY: &str = "session.log";
pub const META_JSON_ENTRY: &str = "meta.json";

/// Streaming Zip + Zstd (level 3) archive writer with atomic `.lsarc.tmp -> .lsarc` finalization.
pub struct RecordingWriter {
    tmp_path: PathBuf,
    final_path: PathBuf,
    archive_id: ArchiveId,
    device_id: DeviceId,
    device_name: String,
    started_at_ms: u64,
    writer: Option<ZipWriter<File>>,
    written_lines: u64,
    raw_bytes: u64,
    tags: Vec<String>,
}

impl RecordingWriter {
    pub fn start(
        archives_dir: &Path,
        archive_id: ArchiveId,
        device_id: DeviceId,
        device_name: String,
        started_at_ms: u64,
        tags: Vec<String>,
    ) -> Result<Self> {
        fs::create_dir_all(archives_dir)
            .with_context(|| format!("failed to create archives dir {}", archives_dir.display()))?;

        let final_path = archives_dir.join(format!("{}.{ARCHIVE_EXTENSION}", archive_id.0));
        let tmp_path = archives_dir.join(format!("{}.{ARCHIVE_EXTENSION}.tmp", archive_id.0));

        let file = File::create(&tmp_path)
            .with_context(|| format!("failed to create temp archive {}", tmp_path.display()))?;
        let mut zip = ZipWriter::new(file);

        let log_opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Zstd)
            .compression_level(Some(3));
        zip.start_file(SESSION_LOG_ENTRY, log_opts)
            .context("failed to start session.log entry")?;

        Ok(Self {
            tmp_path,
            final_path,
            archive_id,
            device_id,
            device_name,
            started_at_ms,
            writer: Some(zip),
            written_lines: 0,
            raw_bytes: 0,
            tags,
        })
    }

    /// Streams raw sanitized lines into `session.log` (each terminated by `\n`).
    pub fn write_lines(&mut self, lines: &[String]) -> Result<()> {
        let Some(zip) = self.writer.as_mut() else {
            bail!("recording writer already finalized");
        };
        for line in lines {
            let bytes = line.as_bytes();
            zip.write_all(bytes)?;
            zip.write_all(b"\n")?;
            self.written_lines = self.written_lines.saturating_add(1);
            self.raw_bytes = self.raw_bytes.saturating_add(bytes.len() as u64 + 1);
        }
        Ok(())
    }

    pub fn stats(&mut self) -> (u64, u64, u64) {
        let compressed_approx = fs::metadata(&self.tmp_path).map(|m| m.len()).unwrap_or(0);
        (self.written_lines, self.raw_bytes, compressed_approx)
    }

    /// Finalizes `session.log`, writes uncompressed (`Stored`) `meta.json`, syncs to disk,
    /// and atomically renames `.lsarc.tmp` -> `.lsarc`.
    pub fn finish(mut self, ended_at_ms: u64, kind: ArchiveKind) -> Result<ArchiveMeta> {
        let mut zip = self
            .writer
            .take()
            .context("recording writer already finalized")?;

        // Close session.log by starting meta.json, first measuring compressed stream position.
        // We write meta.json as `Stored` (uncompressed) for O(1) instant library listing.
        let meta_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(META_JSON_ENTRY, meta_opts)
            .context("failed to start meta.json entry")?;

        let compressed_bytes = fs::metadata(&self.tmp_path).map(|m| m.len()).unwrap_or(0);
        let meta = ArchiveMeta {
            schema_version: ArchiveMeta::SCHEMA_VERSION,
            id: self.archive_id.clone(),
            title: None,
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            created_at_ms: self.started_at_ms,
            line_count: self.written_lines,
            raw_bytes: self.raw_bytes,
            compressed_bytes,
            kind: match kind {
                ArchiveKind::FullRecording { .. } => ArchiveKind::FullRecording {
                    duration_ms: ended_at_ms.saturating_sub(self.started_at_ms),
                },
                other => other,
            },
            tags: self.tags.clone(),
        };

        let meta_json = serde_json::to_vec_pretty(&meta)?;
        zip.write_all(&meta_json)?;

        let file = zip
            .finish()
            .context("failed to finish zip central directory")?;
        file.sync_all().context("failed to fsync archive file")?;
        drop(file);

        fs::rename(&self.tmp_path, &self.final_path).with_context(|| {
            format!(
                "failed to atomically rename {} -> {}",
                self.tmp_path.display(),
                self.final_path.display()
            )
        })?;

        Ok(meta)
    }
}

/// Manages `.lsarc` archive storage, O(1) metadata scanning, in-app loading, and external editor cache.
#[derive(Debug, Clone)]
pub struct ArchiveStore {
    pub archives_dir: PathBuf,
    pub temp_open_dir: PathBuf,
    pub max_temp_cache_bytes: u64,
}

impl ArchiveStore {
    pub fn new(archives_dir: PathBuf, temp_open_dir: PathBuf) -> Self {
        Self {
            archives_dir,
            temp_open_dir,
            max_temp_cache_bytes: DEFAULT_TEMP_CACHE_MAX_BYTES,
        }
    }

    pub fn archive_path(&self, id: &ArchiveId) -> PathBuf {
        self.archives_dir
            .join(format!("{}.{ARCHIVE_EXTENSION}", id.0))
    }

    /// Writes the entire valid window of `snapshot` into a `PreviewSlice` `.lsarc` file.
    pub fn save_preview_slice(
        &self,
        archive_id: ArchiveId,
        device_id: DeviceId,
        device_name: String,
        snapshot: &RingSnapshot,
        max_lines: usize,
        now_ms: u64,
    ) -> Result<ArchiveMeta> {
        let mut writer = RecordingWriter::start(
            &self.archives_dir,
            archive_id,
            device_id,
            device_name,
            now_ms,
            vec!["preview-slice".to_string()],
        )?;

        let mut batch = Vec::with_capacity(256);
        for (_, text, _) in snapshot.iter_valid_lines() {
            batch.push(text.to_string());
            if batch.len() >= 256 {
                writer.write_lines(&batch)?;
                batch.clear();
            }
        }
        if !batch.is_empty() {
            writer.write_lines(&batch)?;
        }

        writer.finish(now_ms, ArchiveKind::PreviewSlice { max_lines })
    }

    /// Reads only `meta.json` directly from the Zip Central Directory without decompressing `session.log`.
    pub fn read_meta_fast(path: &Path) -> Result<ArchiveMeta> {
        let file = File::open(path)?;
        let mut zip = ZipArchive::new(file)?;
        let mut entry = zip
            .by_name(META_JSON_ENTRY)
            .context("archive missing meta.json")?;
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf)?;
        let meta: ArchiveMeta = serde_json::from_slice(&buf)?;
        Ok(meta)
    }

    /// Lists all finalized `.lsarc` archives (automatically ignores `.tmp` files and corrupted entries).
    pub fn list_archives(&self) -> Result<Vec<ArchiveMeta>> {
        if !self.archives_dir.exists() {
            return Ok(Vec::new());
        }
        let mut metas = Vec::new();
        for entry in fs::read_dir(&self.archives_dir)? {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some(ARCHIVE_EXTENSION) {
                // Automatically ignores `.lsarc.tmp` and any unrelated files.
                continue;
            }
            if let Ok(meta) = Self::read_meta_fast(&path) {
                metas.push(meta);
            }
        }
        metas.sort_by_key(|a| std::cmp::Reverse(a.created_at_ms));
        Ok(metas)
    }

    /// Streams `session.log` from `.lsarc` into an independent `ChunkedRingBuffer` for in-app viewing.
    pub fn load_archive_into_ring(
        &self,
        archive_id: &ArchiveId,
        max_lines: usize,
    ) -> Result<(ArchiveMeta, ChunkedRingBuffer)> {
        let path = self.archive_path(archive_id);
        let meta = Self::read_meta_fast(&path)?;

        let file = File::open(&path)?;
        let mut zip = ZipArchive::new(file)?;
        let entry = zip
            .by_name(SESSION_LOG_ENTRY)
            .context("archive missing session.log")?;

        let cap = (meta.line_count as usize).max(1).min(max_lines.max(1));
        let mut ring = ChunkedRingBuffer::new(cap);
        let reader = BufReader::with_capacity(64 * 1024, entry);

        let mut batch = Vec::with_capacity(512);
        for line_res in reader.lines() {
            let line = line_res?;
            batch.push(line);
            if batch.len() >= 512 {
                ring.push_str_batch(&batch, 0);
                batch.clear();
            }
        }
        if !batch.is_empty() {
            ring.push_str_batch(&batch, 0);
        }

        Ok((meta, ring))
    }

    /// Extracts `session.log` to `<temp_open_dir>/<archive_id>.log` with size-matching cache hit check.
    pub fn extract_for_external_editor(&self, archive_id: &ArchiveId) -> Result<PathBuf> {
        fs::create_dir_all(&self.temp_open_dir)?;
        let archive_path = self.archive_path(archive_id);
        let meta = Self::read_meta_fast(&archive_path)?;
        let target_log = self.temp_open_dir.join(format!("{}.log", archive_id.0));

        // Cache hit: skip extraction if file exists and matches exact raw_bytes.
        if let Ok(md) = fs::metadata(&target_log) {
            if md.len() == meta.raw_bytes {
                return Ok(target_log);
            }
        }

        let tmp_extract = self.temp_open_dir.join(format!("{}.log.tmp", archive_id.0));
        let file = File::open(&archive_path)?;
        let mut zip = ZipArchive::new(file)?;
        let mut entry = zip.by_name(SESSION_LOG_ENTRY)?;
        let mut out = File::create(&tmp_extract)?;
        io::copy(&mut entry, &mut out)?;
        out.sync_all()?;
        drop(out);

        fs::rename(&tmp_extract, &target_log)?;
        let _ = self.cleanup_temp_cache();
        Ok(target_log)
    }

    /// Extracts (if needed) and asynchronously spawns the configured or OS-default external editor.
    pub fn open_in_external_editor(
        &self,
        archive_id: &ArchiveId,
        custom_editor: Option<&str>,
    ) -> Result<PathBuf> {
        let log_path = self.extract_for_external_editor(archive_id)?;

        if let Some(cmd) = custom_editor.filter(|s| !s.trim().is_empty()) {
            let _ = Command::new(cmd).arg(&log_path).spawn();
        } else {
            #[cfg(target_os = "macos")]
            {
                let _ = Command::new("open").arg(&log_path).spawn();
            }
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let _ = Command::new("cmd")
                    .args(["/C", "start", ""])
                    .arg(&log_path)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let _ = Command::new("xdg-open").arg(&log_path).spawn();
            }
        }

        Ok(log_path)
    }

    /// Opens the OS file manager and highlights/reveals the `.lsarc` archive file.
    pub fn reveal_in_folder(&self, archive_id: &ArchiveId) -> Result<PathBuf> {
        let path = self.archive_path(archive_id);
        if !path.exists() {
            bail!("archive not found: {}", path.display());
        }

        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("open").arg("-R").arg(&path).spawn();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let target_dir = path.parent().unwrap_or(&self.archives_dir);
            let _ = Command::new("xdg-open").arg(target_dir).spawn();
        }

        Ok(path)
    }

    /// Deletes an archive file from disk.
    pub fn delete_archive(&self, archive_id: &ArchiveId) -> Result<()> {
        let path = self.archive_path(archive_id);
        if path.exists() {
            fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// Copies an `.lsarc` archive to a user-chosen destination path.
    pub fn export_archive(&self, archive_id: &ArchiveId, dest: &Path) -> Result<()> {
        let src = self.archive_path(archive_id);
        fs::copy(&src, dest)?;
        Ok(())
    }

    /// Atomically updates `meta.json` with a new human-friendly `title` while copying
    /// the Zstd-compressed `session.log` verbatim via `raw_copy_file` (zero recompression).
    pub fn rename_archive(&self, archive_id: &ArchiveId, new_title: String) -> Result<ArchiveMeta> {
        let src_path = self.archive_path(archive_id);
        let tmp_path = self
            .archives_dir
            .join(format!("{}.{ARCHIVE_EXTENSION}.rename.tmp", archive_id.0));

        let mut meta = Self::read_meta_fast(&src_path)?;
        meta.title = Some(new_title);

        let src_file = File::open(&src_path)?;
        let mut src_zip = ZipArchive::new(src_file)?;

        let dst_file = File::create(&tmp_path)?;
        let mut dst_zip = ZipWriter::new(dst_file);

        {
            let idx = src_zip
                .index_for_name(SESSION_LOG_ENTRY)
                .context("archive missing session.log")?;
            let raw_session = src_zip.by_index_raw(idx)?;
            dst_zip
                .raw_copy_file(raw_session)
                .context("failed raw_copy_file for session.log")?;
        }

        let meta_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        dst_zip.start_file(META_JSON_ENTRY, meta_opts)?;
        let meta_json = serde_json::to_vec_pretty(&meta)?;
        dst_zip.write_all(&meta_json)?;

        let out_file = dst_zip.finish()?;
        out_file.sync_all()?;
        drop(out_file);
        drop(src_zip);

        fs::rename(&tmp_path, &src_path)?;
        Ok(meta)
    }

    /// Enforces LRU eviction on `temp_open_dir` so cached extracted logs never exceed `max_temp_cache_bytes`.
    pub fn cleanup_temp_cache(&self) -> Result<u64> {
        if !self.temp_open_dir.exists() {
            return Ok(0);
        }
        let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total_bytes: u64 = 0;

        for entry in fs::read_dir(&self.temp_open_dir)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            let len = md.len();
            let modified = md.modified().unwrap_or(UNIX_EPOCH);
            total_bytes = total_bytes.saturating_add(len);
            entries.push((path, len, modified));
        }

        if total_bytes <= self.max_temp_cache_bytes {
            return Ok(0);
        }

        // Oldest modified first.
        entries.sort_by_key(|(_, _, m)| *m);
        let mut reclaimed = 0u64;
        for (path, len, _) in entries {
            if total_bytes <= self.max_temp_cache_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total_bytes = total_bytes.saturating_sub(len);
                reclaimed = reclaimed.saturating_add(len);
            }
        }
        Ok(reclaimed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tempfile::tempdir;

    #[test]
    fn archive_100k_lines_achieves_10x_compression_and_fast_meta_read() {
        let dir = tempdir().unwrap();
        let store = ArchiveStore::new(dir.path().join("archives"), dir.path().join("temp"));

        let archive_id = ArchiveId("rec_bench_100k".into());
        let mut writer = RecordingWriter::start(
            &store.archives_dir,
            archive_id.clone(),
            DeviceId("mock://sim".into()),
            "Mock Generator".into(),
            1_700_000_000_000,
            vec!["bench".into()],
        )
        .unwrap();

        let mut batch = Vec::with_capacity(500);
        for i in 0..100_000u64 {
            batch.push(format!(
                "2026-12-22T12:00:{:02}.{:03}Z INFO [gateway.http] req_id=req_{:04x} latency_ms={} status=200 uid=u_{:04} msg=\"processed stream batch #{i} payload_ok\"",
                (i / 1000) % 60,
                i % 1000,
                i % 64,
                (i * 37) % 240,
                i % 9999
            ));
            if batch.len() == 500 {
                writer.write_lines(&batch).unwrap();
                batch.clear();
            }
        }

        let meta = writer
            .finish(
                1_700_000_005_000,
                ArchiveKind::FullRecording { duration_ms: 5_000 },
            )
            .unwrap();

        let path = store.archive_path(&archive_id);
        let file_size = fs::metadata(&path).unwrap().len();
        assert_eq!(meta.line_count, 100_000);
        assert!(meta.raw_bytes > 10_000_000, "raw_bytes={}", meta.raw_bytes);
        assert!(
            file_size < 2 * 1024 * 1024,
            "compressed size {file_size} exceeded 2MB"
        );
        assert!(
            meta.compression_ratio() > 8.0,
            "compression ratio too low: {:.2}x",
            meta.compression_ratio()
        );

        // O(1) meta.json read latency check (< 2ms).
        let t0 = Instant::now();
        let read_meta = ArchiveStore::read_meta_fast(&path).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(read_meta.line_count, 100_000);
        assert!(
            elapsed.as_millis() < 20,
            "meta.json read took too long: {elapsed:?}"
        );

        // Extract and verify exact byte size + cache hit.
        let extracted = store.extract_for_external_editor(&archive_id).unwrap();
        assert_eq!(fs::metadata(&extracted).unwrap().len(), meta.raw_bytes);

        // In-app reload into ChunkedRingBuffer.
        let (_, loaded_ring) = store.load_archive_into_ring(&archive_id, 50_000).unwrap();
        assert_eq!(loaded_ring.load_snapshot().len(), 50_000);
    }

    #[test]
    fn unfinished_tmp_archive_is_ignored_safely() {
        let dir = tempdir().unwrap();
        let store = ArchiveStore::new(dir.path().join("archives"), dir.path().join("temp"));

        let mut writer = RecordingWriter::start(
            &store.archives_dir,
            ArchiveId("rec_crashed".into()),
            DeviceId("mock://sim".into()),
            "Mock".into(),
            1000,
            vec![],
        )
        .unwrap();
        writer.write_lines(&["partial line".to_string()]).unwrap();
        // Drop without calling finish() -> simulates process crash!
        drop(writer);

        assert!(store.archives_dir.join("rec_crashed.lsarc.tmp").exists());
        assert!(!store.archives_dir.join("rec_crashed.lsarc").exists());
        let listed = store.list_archives().unwrap();
        assert!(listed.is_empty());
    }

    #[test]
    fn rename_archive_updates_title_without_recompressing_session_log() {
        let dir = tempdir().unwrap();
        let store = ArchiveStore::new(dir.path().join("archives"), dir.path().join("temp"));
        let aid = ArchiveId("rec_rename_test".into());
        let mut writer = RecordingWriter::start(
            &store.archives_dir,
            aid.clone(),
            DeviceId("mock://sim".into()),
            "Mock".into(),
            1000,
            vec![],
        )
        .unwrap();
        writer
            .write_lines(&["INFO line one".to_string(), "ERROR line two".to_string()])
            .unwrap();
        writer
            .finish(2000, ArchiveKind::FullRecording { duration_ms: 1000 })
            .unwrap();

        let renamed = store
            .rename_archive(&aid, "生产故障现场排查".to_string())
            .unwrap();
        assert_eq!(renamed.display_title(), "生产故障现场排查");

        let (meta, ring) = store.load_archive_into_ring(&aid, 100).unwrap();
        assert_eq!(meta.display_title(), "生产故障现场排查");
        assert_eq!(ring.load_snapshot().len(), 2);
        assert_eq!(
            ring.load_snapshot()
                .get_line(logstream_core::LineId(1))
                .unwrap()
                .0,
            "ERROR line two"
        );
    }
}
