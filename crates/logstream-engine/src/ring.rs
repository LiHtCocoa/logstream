use arc_swap::ArcSwap;
use logstream_core::LineId;
use std::collections::VecDeque;
use std::sync::Arc;

/// Max byte capacity of an active tail chunk before freezing (32 KiB).
pub const CHUNK_MAX_BYTES: usize = 32 * 1024;
/// Max line count of an active tail chunk before freezing (512 lines).
pub const CHUNK_MAX_LINES: usize = 512;

/// Compact per-line metadata: fixed 16 bytes per line (50,000 lines ≈ 800 KiB).
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
#[repr(C)]
pub struct LineMeta {
    /// Start byte offset inside `LogChunk::bytes`.
    pub offset: u32,
    /// Byte length of the sanitized UTF-8 line (without trailing `\r\n`).
    pub len: u32,
    /// Monotonic arrival timestamp in milliseconds for glow decay computation.
    pub arrived_at_ms: u64,
}

/// Immutable contiguous chunk of UTF-8 log lines shared lock-free via `Arc`.
#[derive(Debug, Clone)]
pub struct LogChunk {
    pub start_line_id: LineId,
    pub bytes: Vec<u8>,
    pub lines: Vec<LineMeta>,
}

impl LogChunk {
    pub fn new(start_line_id: LineId) -> Self {
        Self {
            start_line_id,
            bytes: Vec::with_capacity(CHUNK_MAX_BYTES),
            lines: Vec::with_capacity(CHUNK_MAX_LINES),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    #[inline]
    pub fn last_line_id(&self) -> Option<LineId> {
        if self.lines.is_empty() {
            None
        } else {
            Some(LineId(self.start_line_id.0 + self.lines.len() as u64 - 1))
        }
    }

    #[inline]
    pub fn get_line(&self, id: LineId) -> Option<(&str, u64)> {
        if id < self.start_line_id {
            return None;
        }
        let idx = (id.0 - self.start_line_id.0) as usize;
        let meta = *self.lines.get(idx)?;
        let start = meta.offset as usize;
        let end = start + meta.len as usize;
        let slice = self.bytes.get(start..end)?;
        // SAFETY invariant: all bytes appended into `LogChunk::bytes` are sanitized valid UTF-8.
        let text = std::str::from_utf8(slice).ok()?;
        Some((text, meta.arrived_at_ms))
    }
}

/// Immutable, lock-free snapshot exposed to UI and background filter threads.
#[derive(Debug, Clone)]
pub struct RingSnapshot {
    /// Logical window start (strictly enforces `newest - oldest < max_lines`).
    pub oldest_line_id: LineId,
    pub newest_line_id: Option<LineId>,
    /// Chunks ordered strictly ascending by `start_line_id`.
    pub chunks: Vec<Arc<LogChunk>>,
    pub last_batch_arrived_ms: u64,
    pub last_batch_delta: u64,
}

impl Default for RingSnapshot {
    fn default() -> Self {
        Self {
            oldest_line_id: LineId::ZERO,
            newest_line_id: None,
            chunks: Vec::new(),
            last_batch_arrived_ms: 0,
            last_batch_delta: 0,
        }
    }
}

impl RingSnapshot {
    /// Number of logical lines currently retained in the bounded preview window.
    #[inline]
    pub fn len(&self) -> usize {
        match self.newest_line_id {
            None => 0,
            Some(newest) if newest < self.oldest_line_id => 0,
            Some(newest) => (newest.0 - self.oldest_line_id.0 + 1) as usize,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn oldest_opt(&self) -> Option<LineId> {
        if self.is_empty() {
            None
        } else {
            Some(self.oldest_line_id)
        }
    }

    /// Maps a 0-based visible index in `[0, self.len())` to its logical `LineId`.
    #[inline]
    pub fn line_id_at(&self, index: usize) -> Option<LineId> {
        if index >= self.len() {
            return None;
        }
        Some(LineId(self.oldest_line_id.0 + index as u64))
    }

    /// Maps a logical `LineId` back to its 0-based index in the current window.
    #[inline]
    pub fn index_of(&self, id: LineId) -> Option<usize> {
        let newest = self.newest_line_id?;
        if id < self.oldest_line_id || id > newest {
            return None;
        }
        Some((id.0 - self.oldest_line_id.0) as usize)
    }

    /// O(log K) random access by logical `LineId` returning `(&str, arrived_at_ms)`.
    pub fn get_line(&self, id: LineId) -> Option<(&str, u64)> {
        let newest = self.newest_line_id?;
        if id < self.oldest_line_id || id > newest || self.chunks.is_empty() {
            return None;
        }
        // Find the rightmost chunk whose `start_line_id <= id`.
        let pos = self
            .chunks
            .partition_point(|chunk| chunk.start_line_id <= id);
        if pos == 0 {
            return None;
        }
        self.chunks[pos - 1].get_line(id)
    }

    /// Iterates all valid lines in `[oldest_line_id..=newest_line_id]` in ascending order.
    pub fn iter_valid_lines(&self) -> impl Iterator<Item = (LineId, &str, u64)> {
        let oldest = self.oldest_line_id;
        let newest = self.newest_line_id;
        self.chunks.iter().flat_map(move |chunk| {
            let start = chunk.start_line_id.0;
            chunk.lines.iter().enumerate().filter_map(move |(i, meta)| {
                let id = LineId(start + i as u64);
                let max_id = newest?;
                if id < oldest || id > max_id {
                    return None;
                }
                let s = meta.offset as usize;
                let e = s + meta.len as usize;
                let text = std::str::from_utf8(chunk.bytes.get(s..e)?).ok()?;
                Some((id, text, meta.arrived_at_ms))
            })
        })
    }

    /// Total physical byte footprint of all retained chunks (for diagnostics/stress tests).
    pub fn physical_bytes(&self) -> usize {
        self.chunks
            .iter()
            .map(|c| c.bytes.capacity() + c.lines.capacity() * std::mem::size_of::<LineMeta>())
            .sum()
    }
}

/// High-throughput chunked ring buffer with lock-free `ArcSwap<RingSnapshot>` publishing.
pub struct ChunkedRingBuffer {
    max_lines: usize,
    next_line_id: u64,
    oldest_line_id: u64,
    frozen: VecDeque<Arc<LogChunk>>,
    active: LogChunk,
    published: Arc<ArcSwap<RingSnapshot>>,
}

impl ChunkedRingBuffer {
    pub fn new(max_lines: usize) -> Self {
        let max_lines = max_lines.max(1);
        Self {
            max_lines,
            next_line_id: 0,
            oldest_line_id: 0,
            frozen: VecDeque::new(),
            active: LogChunk::new(LineId::ZERO),
            published: Arc::new(ArcSwap::from_pointee(RingSnapshot::default())),
        }
    }

    /// Returns a cloneable lock-free snapshot reader handle.
    pub fn snapshot_handle(&self) -> Arc<ArcSwap<RingSnapshot>> {
        Arc::clone(&self.published)
    }

    /// Loads the latest published immutable snapshot without locking.
    pub fn load_snapshot(&self) -> Arc<RingSnapshot> {
        self.published.load_full()
    }

    pub fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// Clears all buffered lines and publishes an empty snapshot.
    pub fn clear(&mut self) {
        self.next_line_id = 0;
        self.oldest_line_id = 0;
        self.frozen.clear();
        self.active = LogChunk::new(LineId::ZERO);
        self.published.store(Arc::new(RingSnapshot::default()));
    }

    /// Sanitizes raw bytes into UTF-8 (lossy) and strips trailing `\r` / `\n`,
    /// then appends a batch of lines sharing `arrived_at_ms` and publishes a new snapshot.
    pub fn push_raw_batch<I, B>(&mut self, raw_lines: I, arrived_at_ms: u64) -> Arc<RingSnapshot>
    where
        I: IntoIterator<Item = B>,
        B: AsRef<[u8]>,
    {
        let mut added: u64 = 0;
        for raw in raw_lines {
            let mut slice = raw.as_ref();
            while let Some(&last) = slice.last() {
                if last == b'\n' || last == b'\r' {
                    slice = &slice[..slice.len() - 1];
                } else {
                    break;
                }
            }
            let sanitized = String::from_utf8_lossy(slice);
            self.append_sanitized_line(&sanitized, arrived_at_ms);
            added += 1;
        }

        if added == 0 {
            return self.load_snapshot();
        }

        self.publish(arrived_at_ms, added)
    }

    /// Appends a batch of already-valid UTF-8 strings (stripping trailing `\r\n`) and publishes.
    pub fn push_str_batch<I, S>(&mut self, lines: I, arrived_at_ms: u64) -> Arc<RingSnapshot>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut added: u64 = 0;
        for line in lines {
            let trimmed = line.as_ref().trim_end_matches(&['\r', '\n'][..]);
            self.append_sanitized_line(trimmed, arrived_at_ms);
            added += 1;
        }
        if added == 0 {
            return self.load_snapshot();
        }
        self.publish(arrived_at_ms, added)
    }

    fn append_sanitized_line(&mut self, text: &str, arrived_at_ms: u64) {
        let bytes = text.as_bytes();
        // Freeze active chunk if appending would exceed byte or line threshold (unless active is empty).
        if !self.active.is_empty()
            && (self.active.bytes.len() + bytes.len() > CHUNK_MAX_BYTES
                || self.active.lines.len() >= CHUNK_MAX_LINES)
        {
            let frozen_chunk =
                std::mem::replace(&mut self.active, LogChunk::new(LineId(self.next_line_id)));
            self.frozen.push_back(Arc::new(frozen_chunk));
        }

        if self.active.is_empty() {
            self.active.start_line_id = LineId(self.next_line_id);
        }

        let offset = self.active.bytes.len() as u32;
        self.active.bytes.extend_from_slice(bytes);
        let len = bytes.len() as u32;
        self.active.lines.push(LineMeta {
            offset,
            len,
            arrived_at_ms,
        });

        self.next_line_id = self.next_line_id.saturating_add(1);
        let new_oldest = self.next_line_id.saturating_sub(self.max_lines as u64);
        if new_oldest > self.oldest_line_id {
            self.oldest_line_id = new_oldest;
        }

        // O(1) whole-chunk physical eviction once the oldest frozen chunk is completely outside window.
        while let Some(front) = self.frozen.front() {
            if let Some(last_id) = front.last_line_id() {
                if last_id.0 < self.oldest_line_id {
                    self.frozen.pop_front();
                    continue;
                }
            }
            break;
        }
    }

    fn publish(&self, arrived_at_ms: u64, delta: u64) -> Arc<RingSnapshot> {
        let mut chunks = Vec::with_capacity(self.frozen.len() + 1);
        for c in &self.frozen {
            chunks.push(Arc::clone(c));
        }
        if !self.active.is_empty() {
            chunks.push(Arc::new(self.active.clone()));
        }

        let newest_line_id = if self.next_line_id == 0 {
            None
        } else {
            Some(LineId(self.next_line_id - 1))
        };

        let snapshot = Arc::new(RingSnapshot {
            oldest_line_id: LineId(self.oldest_line_id),
            newest_line_id,
            chunks,
            last_batch_arrived_ms: arrived_at_ms,
            last_batch_delta: delta,
        });
        self.published.store(Arc::clone(&snapshot));
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_meta_is_16_bytes() {
        assert_eq!(std::mem::size_of::<LineMeta>(), 16);
    }

    #[test]
    fn ring_buffer_enforces_exact_window_and_binary_search() {
        let mut ring = ChunkedRingBuffer::new(1_000);
        for batch in 0..50u64 {
            let lines: Vec<String> = (0..100)
                .map(|i| format!("line-{} 中文🚀\r\n", batch * 100 + i))
                .collect();
            ring.push_str_batch(&lines, 1000 + batch * 16);
        }

        let snap = ring.load_snapshot();
        assert_eq!(snap.len(), 1_000);
        assert_eq!(snap.oldest_line_id, LineId(4_000));
        assert_eq!(snap.newest_line_id, Some(LineId(4_999)));

        // Evicted line returns None
        assert!(snap.get_line(LineId(3_999)).is_none());

        // Oldest and newest lines resolve accurately with \r\n stripped
        let (first_text, _) = snap.get_line(LineId(4_000)).unwrap();
        assert_eq!(first_text, "line-4000 中文🚀");
        let (last_text, _) = snap.get_line(LineId(4_999)).unwrap();
        assert_eq!(last_text, "line-4999 中文🚀");
    }

    #[test]
    fn stress_500k_lines_stays_bounded_at_50k_with_stable_memory() {
        let mut ring = ChunkedRingBuffer::new(50_000);
        let mut mem_at_100k = 0usize;
        let mut mem_at_500k = 0usize;

        for batch in 0..2_000u64 {
            let lines: Vec<String> = (0..250)
                .map(|i| {
                    let id = batch * 250 + i;
                    format!(
                        "2026-12-22T12:00:00.123Z INFO [gateway.http] req_id=req_{:08x} latency_ms={} status=200 payload=ok",
                        id,
                        id % 97
                    )
                })
                .collect();
            let snap = ring.push_str_batch(&lines, 1_000 + batch * 5);
            if batch == 400 {
                mem_at_100k = snap.physical_bytes();
            }
            if batch == 1_999 {
                mem_at_500k = snap.physical_bytes();
            }
        }

        let snap = ring.load_snapshot();
        assert_eq!(snap.len(), 50_000);
        assert_eq!(snap.oldest_line_id, LineId(450_000));
        assert_eq!(snap.newest_line_id, Some(LineId(499_999)));
        // Physical memory must not grow unboundedly between 100k and 500k lines.
        assert!(
            mem_at_500k <= mem_at_100k + 256 * 1024,
            "Memory grew unexpectedly: at 100k={mem_at_100k}, at 500k={mem_at_500k}"
        );
    }

    #[test]
    fn invalid_utf8_is_sanitized_lossily_on_ingest() {
        let mut ring = ChunkedRingBuffer::new(100);
        let bad_bytes: Vec<&[u8]> = vec![b"hello \xff\xfe world\r\n"];
        let snap = ring.push_raw_batch(bad_bytes, 42);
        let (text, ts) = snap.get_line(LineId(0)).unwrap();
        assert_eq!(ts, 42);
        assert!(text.starts_with("hello "));
        assert!(text.ends_with(" world"));
        assert!(text.contains('\u{FFFD}'));
    }
}
