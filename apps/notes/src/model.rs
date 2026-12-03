use crate::config::{GIST_ID, GIST_USER};
use companion_rpc as rpc;
use core::fmt::Write;

pub const MAX_NOTES: usize = 16;
pub const DATA_MAX: usize = 4000;
pub const BODY_MAX: usize = 2048;
pub const BLOB_MAX: usize = 9 + DATA_MAX;
pub const PAGE_BYTES: usize = 240;

const PACE_MS: u32 = 250;
const LONGEST_MS: u32 = 60_000;
const MAGIC: &[u8; 2] = b"NT";
const VERSION: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    Syncing,
    Ok,
    Ask,
    Denied,
    Failed,
    NeedConfig,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Got {
    Nothing,
    Changed,
    Saved,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct NoteSpan {
    pub title_start: u16,
    pub title_len: u16,
    pub body_start: u16,
    pub body_len: u16,
}

pub struct Line {
    buf: [u8; 128],
    len: usize,
}

impl Line {
    pub const fn new() -> Self {
        Self { buf: [0; 128], len: 0 }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let avail = self.buf.len() - self.len;
        let cut = rpc::utf8_cut(s.as_bytes(), avail).as_bytes();
        self.buf[self.len..self.len + cut.len()].copy_from_slice(cut);
        self.len += cut.len();
        if cut.len() < s.len() { Err(core::fmt::Error) } else { Ok(()) }
    }
}

struct Body {
    buf: [u8; BODY_MAX],
    head: Option<rpc::HttpHead>,
    end: usize,
    bad: bool,
}

impl Body {
    const fn new() -> Self {
        Self { buf: [0; BODY_MAX], head: None, end: 0, bad: false }
    }

    fn clear(&mut self) {
        self.head = None;
        self.end = 0;
        self.bad = false;
    }

    fn put(&mut self, index: u8, total: u8, record: &[u8]) {
        if index == 0 {
            self.head = rpc::HttpHead::decode(record);
            self.bad |= self.head.is_none();
            return;
        }
        let at = (index as usize - 1) * rpc::RECORD_MAX;
        let full = record.len() == rpc::RECORD_MAX;
        let to = at + record.len();
        if (index + 1 < total && !full) || record.len() > rpc::RECORD_MAX || to > BODY_MAX {
            self.bad = true;
            return;
        }
        self.buf[at..to].copy_from_slice(record);
        self.end = self.end.max(to);
    }

    fn ok(&self) -> Option<(u16, &[u8])> {
        let h = self.head?;
        let n = h.length as usize;
        if self.bad {
            return None;
        }
        if h.code == 200 && n == self.end {
            Some((200, &self.buf[..n]))
        } else {
            Some((h.code, &[]))
        }
    }
}

pub struct Model {
    raw: [u8; DATA_MAX],
    raw_len: usize,
    pub spans: [NoteSpan; MAX_NOTES],
    pub n: usize,
    pub status: Status,
    pub fetched: Option<i32>,
    call: rpc::Call,
    ids: u8,
    running: bool,
    part: u8,
    seq: u16,
    stage: [u8; DATA_MAX],
    stage_len: usize,
    body: Body,
}

impl Model {
    pub const fn new() -> Self {
        Self {
            raw: [0; DATA_MAX],
            raw_len: 0,
            spans: [NoteSpan { title_start: 0, title_len: 0, body_start: 0, body_len: 0 }; MAX_NOTES],
            n: 0,
            status: Status::Idle,
            fetched: None,
            call: rpc::Call::new(LONGEST_MS),
            ids: 0,
            running: false,
            part: 0,
            seq: 1,
            stage: [0; DATA_MAX],
            stage_len: 0,
            body: Body::new(),
        }
    }

    pub fn configured() -> bool {
        !GIST_ID.is_empty() && GIST_ID != "REPLACE_WITH_YOUR_GIST_ID"
    }

    pub fn load_demo(&mut self) {
        let demo = b"=== Demo: Help\nOpen config.rs in GitHub and set your GIST_ID.\n\nWrite notes like:\n=== Ticket 1\nYour text here.\n\nTap title to hide as clock!";
        let n = demo.len().min(DATA_MAX);
        self.raw[..n].copy_from_slice(&demo[..n]);
        self.raw_len = n;
        self.reparse();
    }

    pub fn title(&self, i: usize) -> &str {
        if i >= self.n {
            return "";
        }
        let s = self.spans[i];
        let a = s.title_start as usize;
        let b = a + s.title_len as usize;
        core::str::from_utf8(&self.raw[a..b]).unwrap_or("?")
    }

    pub fn body(&self, i: usize) -> &str {
        if i >= self.n {
            return "";
        }
        let s = self.spans[i];
        let a = s.body_start as usize;
        let b = a + s.body_len as usize;
        core::str::from_utf8(&self.raw[a..b]).unwrap_or("")
    }

    pub fn silent(&self) -> bool {
        self.call.silent()
    }

    pub fn start_sync(&mut self, now: u32) -> bool {
        if !Self::configured() {
            self.status = Status::NeedConfig;
            return false;
        }
        if self.running && !self.silent() {
            return false;
        }
        self.running = true;
        self.part = 0;
        self.stage_len = 0;
        self.seq = self.seq.wrapping_add(1).max(1);
        self.status = Status::Syncing;
        self.call.now(now);
        true
    }

    pub fn poll(&mut self, now: u32) -> Option<rpc::Msg> {
        if !self.running {
            return None;
        }
        let id = self.call.due(now, &mut self.ids)?;
        self.body.clear();
        let mut url = Line::new();
        let res = if self.part == 0 {
            write!(url, "https://gist.githubusercontent.com/{GIST_USER}/{GIST_ID}/raw?v={}", self.seq)
        } else {
            write!(url, "https://gist.githubusercontent.com/{GIST_USER}/{GIST_ID}/raw/{}.txt?v={}", self.part + 1, self.seq)
        };
        if res.is_err() {
            self.running = false;
            self.status = Status::Failed;
            return None;
        }
        rpc::http_get(id, url.as_str())
    }

    pub fn wait(&self, now: u32) -> u32 {
        if self.running { self.call.wait(now) } else { u32::MAX }
    }

    pub fn reply(&mut self, m: &[u8], now: u32, wall: i32) -> Got {
        if !self.running {
            return Got::Nothing;
        }
        match self.call.take(m) {
            rpc::Got::Nothing => Got::Nothing,
            rpc::Got::Status(s) => {
                self.running = false;
                self.call.stop();
                self.status = match s {
                    rpc::ASK => Status::Ask,
                    rpc::DENIED => Status::Denied,
                    _ => Status::Failed,
                };
                Got::Changed
            }
            rpc::Got::Record { index, total, record, last } => {
                self.body.put(index, total, record);
                if !last {
                    return Got::Nothing;
                }
                match self.body.ok() {
                    Some((200, chunk)) => {
                        let valid = rpc::utf8_cut(chunk, chunk.len()).as_bytes();
                        if self.stage_len > 0 && self.stage_len < DATA_MAX {
                            self.stage[self.stage_len] = b'\n';
                            self.stage_len += 1;
                        }
                        let copy_n = valid.len().min(DATA_MAX - self.stage_len);
                        let valid_fit = rpc::utf8_cut(valid, copy_n).as_bytes();
                        self.stage[self.stage_len..self.stage_len + valid_fit.len()].copy_from_slice(valid_fit);
                        self.stage_len += valid_fit.len();

                        if self.part == 0 && self.stage_len < DATA_MAX {
                            self.part = 1;
                            self.call.after(now, PACE_MS);
                            return Got::Changed;
                        }
                        self.finish_sync(wall)
                    }
                    Some((404, _)) if self.part > 0 => self.finish_sync(wall),
                    _ => {
                        self.running = false;
                        self.call.stop();
                        self.status = Status::Failed;
                        Got::Changed
                    }
                }
            }
        }
    }

    fn finish_sync(&mut self, wall: i32) -> Got {
        self.running = false;
        self.call.stop();
        self.raw[..self.stage_len].copy_from_slice(&self.stage[..self.stage_len]);
        self.raw_len = self.stage_len;
        self.fetched = Some(wall);
        self.status = Status::Ok;
        self.reparse();
        Got::Saved
    }

    pub fn reparse(&mut self) {
        self.n = 0;
        let text = core::str::from_utf8(&self.raw[..self.raw_len]).unwrap_or("");
        if text.trim().is_empty() {
            return;
        }
        let mut cur_title: Option<(u16, u16)> = None;
        let mut body_start = 0usize;
        let mut pos = 0usize;

        for line in text.split('\n') {
            let line_start = pos;
            let line_end = pos + line.len();
            pos = line_end + 1;

            let clean = line.strip_suffix('\r').unwrap_or(line);
            if let Some(rest) = clean.strip_prefix("===") {
                if let Some((ts, tl)) = cur_title {
                    self.push_note(ts, tl, body_start, line_start);
                    if self.n >= MAX_NOTES {
                        return;
                    }
                } else if line_start > 0 && !text[..line_start].trim().is_empty() {
                    self.push_synthetic("Заметка 1", 0, line_start);
                    if self.n >= MAX_NOTES {
                        return;
                    }
                }
                let trimmed = rest.trim();
                let t_off = trimmed.as_ptr() as usize - text.as_ptr() as usize;
                cur_title = Some((t_off as u16, trimmed.len() as u16));
                body_start = pos.min(self.raw_len);
            }
        }

        if let Some((ts, tl)) = cur_title {
            self.push_note(ts, tl, body_start, self.raw_len);
        } else {
            self.push_synthetic("Заметка 1", 0, self.raw_len);
        }
    }

    fn push_note(&mut self, title_start: u16, title_len: u16, body_start: usize, body_end: usize) {
        if self.n >= MAX_NOTES {
            return;
        }
        let s = core::str::from_utf8(&self.raw[body_start.min(self.raw_len)..body_end.min(self.raw_len)]).unwrap_or("");
        let trimmed = s.trim();
        let b_start = if trimmed.is_empty() {
            body_start.min(self.raw_len)
        } else {
            trimmed.as_ptr() as usize - self.raw.as_ptr() as usize
        };
        self.spans[self.n] = NoteSpan {
            title_start,
            title_len,
            body_start: b_start as u16,
            body_len: trimmed.len() as u16,
        };
        self.n += 1;
    }

    fn push_synthetic(&mut self, fallback: &str, body_start: usize, body_end: usize) {
        let _ = fallback;
        self.push_note(0, 0, body_start, body_end);
        if self.n > 0 {
            let i = self.n - 1;
            if self.spans[i].title_len == 0 {
                // empty title_len renders as "Заметка" in UI
                self.spans[i].title_start = 0;
                self.spans[i].title_len = 0;
            }
        }
    }

    pub fn save(&self, out: &mut [u8; BLOB_MAX]) -> usize {
        if self.fetched.is_none() {
            return 0;
        }
        out[..2].copy_from_slice(MAGIC);
        out[2] = VERSION;
        out[3..7].copy_from_slice(&self.fetched.unwrap_or(0).to_le_bytes());
        let n = self.raw_len.min(DATA_MAX);
        out[7..9].copy_from_slice(&(n as u16).to_le_bytes());
        out[9..9 + n].copy_from_slice(&self.raw[..n]);
        9 + n
    }

    pub fn load(&mut self, b: &[u8]) -> bool {
        if b.len() < 9 || &b[..2] != MAGIC || b[2] != VERSION {
            return false;
        }
        let len = u16::from_le_bytes([b[7], b[8]]) as usize;
        if len > DATA_MAX || b.len() < 9 + len {
            return false;
        }
        let valid = rpc::utf8_cut(&b[9..9 + len], len).as_bytes();
        self.raw[..valid.len()].copy_from_slice(valid);
        self.raw_len = valid.len();
        self.fetched = Some(i32::from_le_bytes([b[3], b[4], b[5], b[6]]));
        self.reparse();
        true
    }
}

/// Splits `body` into UTF-8 slices of at most `PAGE_BYTES` bytes. Returns `(slice, total_pages)`.
pub fn page_of(body: &str, page: usize) -> (&str, usize) {
    if body.is_empty() {
        return ("(пусто)", 1);
    }
    let mut count = 0usize;
    let mut start = 0usize;
    let mut chosen = (0usize, 0usize);
    while start < body.len() {
        let rest = &body[start..];
        let mut end = if rest.len() <= PAGE_BYTES {
            rest.len()
        } else {
            let cut = rpc::utf8_cut(rest.as_bytes(), PAGE_BYTES).len();
            rest[..cut]
                .rfind('\n')
                .filter(|&p| p > cut / 3)
                .map(|p| p + 1)
                .or_else(|| rest[..cut].rfind(' ').filter(|&p| p > cut / 3).map(|p| p + 1))
                .unwrap_or(cut)
                .max(1)
        };
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        if count == page {
            chosen = (start, start + end);
        }
        count += 1;
        start += end;
    }
    if page >= count {
        return (chosen_last(body, count), count.max(1));
    }
    (&body[chosen.0..chosen.1], count.max(1))
}

fn chosen_last(body: &str, count: usize) -> &str {
    if count == 0 {
        return "(пусто)";
    }
    page_of(body, count - 1).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tickets_and_roundtrips_storage() {
        let mut m = Model::new();
        let sample = "=== Билет 1\nПервая строка\nВторая строка\n=== Билет 2\nФормула E=mc^2";
        m.raw[..sample.len()].copy_from_slice(sample.as_bytes());
        m.raw_len = sample.len();
        m.fetched = Some(100);
        m.reparse();

        assert_eq!(m.n, 2);
        assert_eq!(m.title(0), "Билет 1");
        assert_eq!(m.body(0), "Первая строка\nВторая строка");
        assert_eq!(m.title(1), "Билет 2");
        assert_eq!(m.body(1), "Формула E=mc^2");

        let mut blob = [0u8; BLOB_MAX];
        let n = m.save(&mut blob);
        let mut restored = Model::new();
        assert!(restored.load(&blob[..n]));
        assert_eq!(restored.n, 2);
        assert_eq!(restored.title(1), "Билет 2");
    }

    #[test]
    fn paginates_cyrillic_without_splitting_utf8() {
        let text = "Очень длинный текст шпаргалки на русском языке, который повторяется много раз. ".repeat(10);
        let (p0, total) = page_of(&text, 0);
        assert!(total >= 3);
        assert!(p0.len() <= PAGE_BYTES);
        let (p1, _) = page_of(&text, 1);
        assert!(!p1.is_empty());
    }
}
