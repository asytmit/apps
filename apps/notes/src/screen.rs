use crate::model::{self, Line, MAX_NOTES, Model, Status, safe_text};
use cmf_wp2_app::lv::*;
use cmf_wp2_app::stock::{self, ACCENT, BLACK, CIRCLE, GREY, ROW_BG, ROW_PRESSED, SCREEN, WHITE};
use core::fmt::Write;

pub const F24: u8 = 1;
const MSG_W: i32 = 340;
const ROW_H: i32 = 76;
const GROUP: usize = 380;

pub type Flush<'a> = dyn FnMut(&mut Batch) -> Result<(), LvError> + 'a;

fn room_n(b: &mut Batch, flush: &mut Flush, need: usize) -> Result<(), LvError> {
    if b.bytes().len() + need > BUF { flush(b) } else { Ok(()) }
}

fn room(b: &mut Batch, flush: &mut Flush) -> Result<(), LvError> {
    room_n(b, flush, GROUP)
}

pub fn fonts(b: &mut Batch) -> Result<(), LvError> {
    stock::font(b)?;
    b.font(F24, StockFont::F24M)
}

pub fn theme(b: &mut Batch) -> Result<(), LvError> {
    stock::theme(b)?;
    b.style(ROOT, Prop::BgColor, 0, BLACK)
}

fn root(b: &mut Batch) -> Result<Obj, LvError> {
    let r = b.create(Class::Obj, ROOT)?;
    b.size(r, SCREEN, SCREEN)?;
    for p in [Prop::PadTop, Prop::PadLeft, Prop::PadRight, Prop::BorderWidth, Prop::BgOpa, Prop::Radius] {
        b.style(r, p, 0, 0)?;
    }
    b.style(r, Prop::TextAlign, 0, 2)?;
    b.flags(r, &[Flag::Hidden], &[Flag::Scrollable])?;
    Ok(r)
}

fn label(b: &mut Batch, parent: Obj, text: &str, w: i32, x: i16, y: i32) -> Result<Obj, LvError> {
    let l = b.create(Class::Label, parent)?;
    b.size(l, w, CONTENT)?;
    b.text(l, safe_text(text))?;
    b.align(l, Align::TopMid, x, y as i16)?;
    Ok(l)
}

fn finish(b: &mut Batch, r: Obj) -> Result<(), LvError> {
    b.flags(r, &[Flag::Scrollable], &[])?;
    b.style(r, Prop::PadBottom, 0, SCREEN / 2)?;
    b.scroll_bar(r)?;
    b.knob(r)?;
    b.flags(r, &[], &[Flag::Hidden])
}

fn status_text(m: &Model) -> Line {
    let mut l = Line::new();
    let _ = match m.status {
        Status::Syncing if m.part == 255 => l.write_str("Загрузка..."),
        Status::Syncing => write!(l, "Загрузка #{}/8...", m.part + 1),
        Status::Ask => l.write_str("Разреши в FMC Companion"),
        Status::Denied => l.write_str("Доступ запрещён в FMC"),
        Status::Failed if !m.err.as_str().is_empty() => l.write_str(m.err.as_str()),
        Status::Failed if m.silent() => l.write_str("Нет связи с телефоном"),
        Status::Failed => l.write_str("Ошибка загрузки"),
        Status::NeedConfig => l.write_str("Демо (укажи GIST_ID)"),
        Status::Ok => write!(l, "Ок: {} Б ({} шт)", m.bytes_used(), m.n),
        Status::Idle => l.write_str("Обновить с телефона"),
    };
    l
}

#[derive(Clone, Copy, Debug)]
pub struct ListView {
    pub root: Obj,
    pub sync: Obj,
    pub rows: [Obj; MAX_NOTES],
    pub n: usize,
}

pub fn list_view(b: &mut Batch, flush: &mut Flush, m: &Model) -> Result<ListView, LvError> {
    room(b, flush)?;
    let r = root(b)?;
    let t = label(b, r, "Заметки", stock::ROW_W - 80, 0, stock::TITLE_Y)?;
    b.style(t, Prop::TextColor, 0, ACCENT)?;

    let mut y = stock::TOP;
    let sync = b.create(Class::Btn, r)?;
    b.size(sync, 310, 56)?;
    b.style(sync, Prop::Radius, 0, CIRCLE)?;
    b.style(sync, Prop::BorderWidth, 0, 0)?;
    b.style(sync, Prop::BgColor, 0, ROW_BG)?;
    b.style(sync, Prop::BgOpa, 0, 255)?;
    b.style(sync, Prop::BgColor, stock::PRESSED, ROW_PRESSED)?;
    b.align(sync, Align::TopMid, 0, y as i16)?;
    b.events(sync, &[Ev::Clicked])?;
    let sl = b.create(Class::Label, sync)?;
    b.style(sl, Prop::TextFont, 0, F24 as i32)?;
    b.style(sl, Prop::TextColor, 0, if m.status == Status::Syncing { ACCENT } else { WHITE })?;
    let st = status_text(m);
    b.text(sl, safe_text(st.as_str()))?;
    b.align(sl, Align::Center, 0, 0)?;
    y += 56 + stock::ROW_GAP;

    let mut v = ListView { root: r, sync, rows: [ROOT; MAX_NOTES], n: m.n };
    if m.n == 0 {
        room(b, flush)?;
        let empty = label(b, r, "Нет заметок.\nНажми кнопку выше.", MSG_W, 0, y + 30)?;
        b.long_mode(empty, LongMode::Wrap)?;
        b.style(empty, Prop::TextColor, 0, GREY)?;
        return finish(b, r).map(|_| v);
    }

    for i in 0..m.n {
        room(b, flush)?;
        let c = stock::card(b, r, ROW_H)?;
        b.align(c, Align::TopMid, 0, y as i16)?;
        b.events(c, &[Ev::Clicked])?;
        b.style(c, Prop::BgColor, stock::PRESSED, ROW_PRESSED)?;
        v.rows[i] = c;

        let mut title = Line::new();
        let raw_t = m.title(i);
        if raw_t.is_empty() {
            let _ = write!(title, "Заметка {}", i + 1);
        } else {
            let _ = title.write_str(raw_t);
        }
        let lbl = b.create(Class::Label, c)?;
        b.size(lbl, stock::ROW_W - 56, 40)?;
        b.long_mode(lbl, LongMode::Dot)?;
        b.style(lbl, Prop::TextAlign, 0, 1)?;
        b.text(lbl, safe_text(title.as_str()))?;
        b.align(lbl, Align::LeftMid, 28, 0)?;
        y += ROW_H + stock::ROW_GAP;
    }

    finish(b, r)?;
    Ok(v)
}

#[derive(Clone, Copy, Debug)]
pub struct ReadView {
    pub root: Obj,
    pub hide: Obj,
    pub prev: Option<Obj>,
    pub next: Option<Obj>,
    pub note: usize,
    pub page: usize,
}

fn nav_btn(b: &mut Batch, r: Obj, text: &str, w: i32, x: i16, y: i16) -> Result<Obj, LvError> {
    let btn = b.create(Class::Btn, r)?;
    b.size(btn, w, 54)?;
    b.style(btn, Prop::Radius, 0, CIRCLE)?;
    b.style(btn, Prop::BorderWidth, 0, 0)?;
    b.style(btn, Prop::BgColor, 0, ROW_BG)?;
    b.style(btn, Prop::BgOpa, 0, 255)?;
    b.style(btn, Prop::BgColor, stock::PRESSED, ROW_PRESSED)?;
    b.align(btn, Align::TopMid, x, y)?;
    b.events(btn, &[Ev::Clicked])?;
    let l = b.create(Class::Label, btn)?;
    b.style(l, Prop::TextColor, 0, WHITE)?;
    b.text(l, safe_text(text))?;
    b.align(l, Align::Center, 0, 0)?;
    Ok(btn)
}

pub fn read_view(b: &mut Batch, flush: &mut Flush, m: &Model, note: usize, page: usize) -> Result<ReadView, u8> {
    room(b, flush).map_err(|_| 1u8)?;
    let r = root(b).map_err(|_| 1u8)?;

    let mut title = Line::new();
    let raw_t = m.title(note);
    if raw_t.is_empty() {
        let _ = write!(title, "Заметка {}", note + 1);
    } else {
        let _ = title.write_str(raw_t);
    }
    let tl = b.create(Class::Label, r).map_err(|_| 1u8)?;
    b.size(tl, stock::ROW_W - 96, 36).map_err(|_| 1u8)?;
    b.long_mode(tl, LongMode::Dot).map_err(|_| 1u8)?;
    b.style(tl, Prop::TextFont, 0, F24 as i32).map_err(|_| 1u8)?;
    b.style(tl, Prop::TextColor, 0, ACCENT).map_err(|_| 1u8)?;
    b.text(tl, safe_text(title.as_str())).map_err(|_| 1u8)?;
    b.align(tl, Align::TopMid, 0, stock::TITLE_Y as i16).map_err(|_| 1u8)?;

    let (chunk, total_pages) = model::page_of(m.body(note), page);
    let page = page.min(total_pages.saturating_sub(1));

    room_n(b, flush, 220).map_err(|_| 2u8)?;
    let body_lbl = label(b, r, chunk, MSG_W, 0, 96).map_err(|_| 2u8)?;
    b.style(body_lbl, Prop::TextFont, 0, F24 as i32).map_err(|_| 2u8)?;
    b.style(body_lbl, Prop::TextAlign, 0, 1).map_err(|_| 2u8)?;
    b.long_mode(body_lbl, LongMode::Wrap).map_err(|_| 2u8)?;

    room_n(b, flush, 160).map_err(|_| 3u8)?;
    let mut pg = Line::new();
    let _ = write!(pg, "{}/{}", page + 1, total_pages);
    let pl = label(b, r, pg.as_str(), 120, 0, 342).map_err(|_| 3u8)?;
    b.style(pl, Prop::TextFont, 0, F24 as i32).map_err(|_| 3u8)?;
    b.style(pl, Prop::TextColor, 0, GREY).map_err(|_| 3u8)?;

    room_n(b, flush, 180).map_err(|_| 4u8)?;
    let hide = nav_btn(b, r, "Часы", 112, 0, 376).map_err(|_| 4u8)?;
    let prev = if page > 0 {
        room_n(b, flush, 180).map_err(|_| 4u8)?;
        Some(nav_btn(b, r, "<", 84, -108, 376).map_err(|_| 4u8)?)
    } else {
        None
    };
    let next = if page + 1 < total_pages {
        room_n(b, flush, 180).map_err(|_| 4u8)?;
        Some(nav_btn(b, r, ">", 84, 108, 376).map_err(|_| 4u8)?)
    } else {
        None
    };

    room_n(b, flush, 100).map_err(|_| 5u8)?;
    finish(b, r).map_err(|_| 5u8)?;
    Ok(ReadView { root: r, hide, prev, next, note, page })
}

#[derive(Clone, Copy, Debug)]
pub struct ClockView {
    pub root: Obj,
    pub area: Obj,
    pub note: usize,
    pub page: usize,
}

pub fn clock_view(b: &mut Batch, flush: &mut Flush, hour: u32, minute: u32, note: usize, page: usize) -> Result<ClockView, LvError> {
    room(b, flush)?;
    let r = root(b)?;
    let area = b.create(Class::Btn, r)?;
    b.size(area, SCREEN, SCREEN)?;
    b.style(area, Prop::BgColor, 0, BLACK)?;
    b.style(area, Prop::BgOpa, 0, 255)?;
    b.style(area, Prop::BorderWidth, 0, 0)?;
    b.align(area, Align::Center, 0, 0)?;
    b.events(area, &[Ev::Clicked])?;

    let mut t = Line::new();
    let _ = write!(t, "{:02}:{:02}", hour % 24, minute % 60);
    let lbl = b.create(Class::Label, area)?;
    b.style(lbl, Prop::TextColor, 0, WHITE)?;
    b.text(lbl, t.as_str())?;
    b.align(lbl, Align::Center, 0, 0)?;

    b.flags(r, &[], &[Flag::Hidden])?;
    Ok(ClockView { root: r, area, note, page })
}

pub fn leave(b: &mut Batch, root: Obj) -> Result<(), LvError> {
    if root != ROOT { b.del(root) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use wp2_core::lvcmd::{self, Table};

    const FONTS: u8 = 0b11;

    fn batch() -> Batch {
        Batch::with_buf(Box::leak(Box::new([0; BUF])))
    }

    fn run<T>(t: &mut Table, b: &mut Batch, build: impl FnOnce(&mut Batch, &mut Flush) -> T) -> T {
        let mut flush = |b: &mut Batch| -> Result<(), LvError> {
            assert_eq!(lvcmd::validate(b.bytes(), t, FONTS), Ok(()));
            for r in lvcmd::records(b.bytes()) {
                lvcmd::apply(t, &r.unwrap());
            }
            b.clear();
            Ok(())
        };
        let out = build(b, &mut flush);
        flush(b).unwrap();
        out
    }

    #[test]
    fn views_validate_cleanly() {
        let mut m = Model::new();
        m.load_demo();
        let mut t = Table::new();
        let mut b = batch();

        let lv = run(&mut t, &mut b, |b, f| {
            theme(b).unwrap();
            list_view(b, f, &m).unwrap()
        });
        run(&mut t, &mut b, |b, _| leave(b, lv.root).unwrap());

        let rv = run(&mut t, &mut b, |b, f| read_view(b, f, &m, 0, 0).unwrap());
        run(&mut t, &mut b, |b, _| leave(b, rv.root).unwrap());

        let cv = run(&mut t, &mut b, |b, f| clock_view(b, f, 12, 30, 0, 0).unwrap());
        run(&mut t, &mut b, |b, _| leave(b, cv.root).unwrap());
    }
}
