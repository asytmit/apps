use crate::config::{GIST_ID, GIST_USER};
use companion_rpc as rpc;
use core::fmt::Write;

pub const MAX_NOTES: usize = 32;
pub const MAX_FILES: u8 = 8;
pub const DATA_MAX: usize = 12_000;
pub const BODY_MAX: usize = 2048;
pub const BLOB_MAX: usize = 9 + DATA_MAX;
pub const PAGE_BYTES: usize = 120;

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

pub fn safe_text(s: &str) -> &str {
    rpc::utf8_cut(s.as_bytes(), 120)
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
    pub err: Line,
    pub fetched: Option<i32>,
    call: rpc::Call,
    ids: u8,
    running: bool,
    pub part: u8,
    nonce: u32,
    stage_len: usize,
    body: Body,
}

fn make_span(raw: &[u8], title_start: u16, title_len: u16, body_start: usize, body_end: usize) -> NoteSpan {
    let b_a = body_start.min(raw.len());
    let b_b = body_end.min(raw.len()).max(b_a);
    let s = core::str::from_utf8(&raw[b_a..b_b]).unwrap_or("");
    let trimmed = s.trim();
    let off = if trimmed.is_empty() {
        b_a
    } else {
        trimmed.as_ptr() as usize - raw.as_ptr() as usize
    };
    NoteSpan {
        title_start,
        title_len,
        body_start: off as u16,
        body_len: trimmed.len() as u16,
    }
}

impl Model {
    pub const fn new() -> Self {
        Self {
            raw: [0; DATA_MAX],
            raw_len: 0,
            spans: [NoteSpan { title_start: 0, title_len: 0, body_start: 0, body_len: 0 }; MAX_NOTES],
            n: 0,
            status: Status::Idle,
            err: Line::new(),
            fetched: None,
            call: rpc::Call::new(LONGEST_MS),
            ids: 0,
            running: false,
            part: 0,
            nonce: 1,
            stage_len: 0,
            body: Body::new(),
        }
    }

    pub fn configured() -> bool {
        !GIST_ID.is_empty() && GIST_ID != "REPLACE_WITH_YOUR_GIST_ID"
    }

    pub fn bytes_used(&self) -> usize {
        self.raw_len
    }

    pub fn load_demo(&mut self) {
        let demo = b"=== Demo: Help\nSet GIST_ID in config.rs.\n\n=== Ticket 1\nUse 1.txt..8.txt in your Gist (up to 2000B each).";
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
        self.nonce = now.wrapping_add(1);
        self.err = Line::new();
        self.status = Status::Syncing;
        self.call.now(now);
        true
    }

    pub fn set_ble_err(&mut self, rc: i32) {
        self.running = false;
        self.call.stop();
        self.status = Status::Failed;
        self.err = Line::new();
        let _ = write!(self.err, "Нет BLE ({})", rc);
    }

    pub fn set_ui_err(&mut self, step: u8) {
        self.status = Status::Failed;
        self.err = Line::new();
        let _ = write!(self.err, "UI Err {}", step);
    }

    pub fn poll(&mut self, now: u32) -> Option<rpc::Msg> {
        if !self.running {
            return None;
        }
        let id = self.call.due(now, &mut self.ids)?;
        self.body.clear();
        let mut url = Line::new();
        let res = if self.part == 255 {
            write!(url, "https://gist.githubusercontent.com/{GIST_USER}/{GIST_ID}/raw?t={}", self.nonce)
        } else {
            write!(url, "https://gist.githubusercontent.com/{GIST_USER}/{GIST_ID}/raw/{}.txt?t={}", self.part + 1, self.nonce)
        };
        if res.is_err() {
            self.set_err("URL > 123 Б");
            return None;
        }
        let Some(msg) = rpc::http_get(id, url.as_str()) else {
            self.set_err("URL слишком длинный");
            return None;
        };
        Some(msg)
    }

    pub fn wait(&self, now: u32) -> u32 {
        if self.running { self.call.wait(now) } else { u32::MAX }
    }

    fn set_err(&mut self, text: &str) {
        self.running = false;
        self.call.stop();
        self.status = Status::Failed;
        self.err = Line::new();
        let _ = self.err.write_str(text);
    }

    pub fn reply(&mut self, m: &[u8], now: u32, wall: i32, stage_blob: &mut [u8; BLOB_MAX]) -> Got {
        if !self.running {
            return Got::Nothing;
        }
        match self.call.take(m) {
            rpc::Got::Nothing => Got::Nothing,
            rpc::Got::Status(s) => {
                self.running = false;
                self.call.stop();
                match s {
                    rpc::ASK => self.status = Status::Ask,
                    rpc::DENIED => self.status = Status::Denied,
                    rpc::TOO_LARGE => {
                        let mut l = Line::new();
                        let _ = write!(l, "{}.txt > 2048 Б!", self.part + 1);
                        self.status = Status::Failed;
                        self.err = l;
                    }
                    rpc::UNAVAILABLE => self.set_err("Нет сети (телефон)"),
                    rpc::BAD_REQUEST => self.set_err("Плохой запрос"),
                    other => {
                        let mut l = Line::new();
                        let _ = write!(l, "RPC ошибка {}", other);
                        self.status = Status::Failed;
                        self.err = l;
                    }
                }
                Got::Changed
            }
            rpc::Got::Record { index, total, record, last } => {
                self.body.put(index, total, record);
                if !last {
                    return Got::Nothing;
                }
                match self.body.ok() {
                    Some((200, chunk)) => {
                        let stage = &mut stage_blob[9..9 + DATA_MAX];
                        let valid = rpc::utf8_cut(chunk, chunk.len()).as_bytes();
                        if self.stage_len > 0 && self.stage_len < DATA_MAX {
                            stage[self.stage_len] = b'\n';
                            self.stage_len += 1;
                        }
                        let copy_n = valid.len().min(DATA_MAX - self.stage_len);
                        let valid_fit = rpc::utf8_cut(valid, copy_n).as_bytes();
                        stage[self.stage_len..self.stage_len + valid_fit.len()].copy_from_slice(valid_fit);
                        self.stage_len += valid_fit.len();

                        if self.part != 255 && self.part + 1 < MAX_FILES && self.stage_len < DATA_MAX {
                            self.part += 1;
                            self.call.after(now, PACE_MS);
                            return Got::Changed;
                        }
                        self.finish_sync(wall, stage_blob)
                    }
                    Some((404, _)) if self.part == 0 => {
                        self.part = 255;
                        self.call.after(now, PACE_MS);
                        Got::Changed
                    }
                    Some((404, _)) if self.part > 0 && self.part < MAX_FILES => {
                        self.finish_sync(wall, stage_blob)
                    }
                    Some((code, _)) => {
                        let mut l = Line::new();
                        let _ = write!(l, "HTTP {}", code);
                        self.running = false;
                        self.call.stop();
                        self.status = Status::Failed;
                        self.err = l;
                        Got::Changed
                    }
                    None => {
                        self.set_err("Битый ответ");
                        Got::Changed
                    }
                }
            }
        }
    }

    fn finish_sync(&mut self, wall: i32, stage_blob: &[u8; BLOB_MAX]) -> Got {
        self.running = false;
        self.call.stop();
        self.raw[..self.stage_len].copy_from_slice(&stage_blob[9..9 + self.stage_len]);
        self.raw_len = self.stage_len;
        self.fetched = Some(wall);
        self.status = Status::Ok;
        self.err = Line::new();
        self.reparse();
        Got::Saved
    }

    pub fn reparse(&mut self) {
        self.n = 0;
        let raw = &self.raw[..self.raw_len];
        let Ok(text) = core::str::from_utf8(raw) else { return };
        if text.trim().is_empty() {
            return;
        }
        let mut spans = [NoteSpan { title_start: 0, title_len: 0, body_start: 0, body_len: 0 }; MAX_NOTES];
        let mut n = 0usize;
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
                    if n < MAX_NOTES {
                        spans[n] = make_span(raw, ts, tl, body_start, line_start);
                        n += 1;
                    }
                } else if line_start > 0 && !text[..line_start].trim().is_empty() {
                    if n < MAX_NOTES {
                        spans[n] = make_span(raw, 0, 0, 0, line_start);
                        n += 1;
                    }
                }
                if n >= MAX_NOTES {
                    break;
                }
                let trimmed = rest.trim();
                let t_off = trimmed.as_ptr() as usize - raw.as_ptr() as usize;
                cur_title = Some((t_off as u16, trimmed.len() as u16));
                body_start = pos.min(raw.len());
            }
        }

        if n < MAX_NOTES {
            if let Some((ts, tl)) = cur_title {
                spans[n] = make_span(raw, ts, tl, body_start, raw.len());
                n += 1;
            } else {
                spans[n] = make_span(raw, 0, 0, 0, raw.len());
                n += 1;
            }
        }

        self.spans = spans;
        self.n = n;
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

        let mut blob = [0u8; BLOB_MAX];
        let n = m.save(&mut blob);
        let mut restored = Model::new();
        assert!(restored.load(&blob[..n]));
        assert_eq!(restored.n, 2);
    }

    #[test]
    fn paginates_cyrillic_under_128_bytes() {
        let text = "Очень длинный текст шпаргалки на русском языке про Вторую мировую войну. ".repeat(10);
        let (p0, total) = page_of(&text, 0);
        assert!(total >= 5);
        assert!(p0.len() <= 128);
        assert!(p0.len() <= PAGE_BYTES);
    }
}
