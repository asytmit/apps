use crate::model::{self, Line, MAX_NOTES, Model, Status};
use cmf_wp2_app::lv::*;
use cmf_wp2_app::stock::{self, ACCENT, BLACK, CIRCLE, GREY, ROW_BG, ROW_PRESSED, SCREEN, WHITE};
use core::fmt::Write;

pub const F24: u8 = 1;
const MSG_W: i32 = 340;
const ROW_H: i32 = 76;
const GROUP: usize = 380;

pub type Flush<'a> = dyn FnMut(&mut Batch) -> Result<(), LvError> + 'a;

fn room(b: &mut Batch, flush: &mut Flush) -> Result<(), LvError> {
    if b.bytes().len() + GROUP > BUF { flush(b) } else { Ok(()) }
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
    b.text(l, text)?;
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

fn status_text(m: &Model) -> &'static str {
    match m.status {
        Status::Syncing => "Загрузка...",
        Status::Ask => "Разреши в FMC Companion",
        Status::Denied => "Доступ запрещён в FMC",
        Status::Failed if m.silent() => "Нет связи с телефоном",
        Status::Failed => "Ошибка загрузки",
        Status::NeedConfig => "Демо (укажи GIST_ID)",
        Status::Ok => "Обновлено",
        Status::Idle => "Обновить с телефона",
    }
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
    b.text(sl, status_text(m))?;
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
        b.text(lbl, title.as_str())?;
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

fn nav_btn(b: &mut Batch, r: Obj, text: &str, x: i16, y: i16) -> Result<Obj, LvError> {
    let btn = b.create(Class::Btn, r)?;
    b.size(btn, 120, 56)?;
    b.style(btn, Prop::Radius, 0, CIRCLE)?;
    b.style(btn, Prop::BorderWidth, 0, 0)?;
    b.style(btn, Prop::BgColor, 0, ROW_BG)?;
    b.style(btn, Prop::BgOpa, 0, 255)?;
    b.style(btn, Prop::BgColor, stock::PRESSED, ROW_PRESSED)?;
    b.align(btn, Align::TopMid, x, y)?;
    b.events(btn, &[Ev::Clicked])?;
    let l = b.create(Class::Label, btn)?;
    b.style(l, Prop::TextColor, 0, WHITE)?;
    b.text(l, text)?;
    b.align(l, Align::Center, 0, 0)?;
    Ok(btn)
}

pub fn read_view(b: &mut Batch, flush: &mut Flush, m: &Model, note: usize, page: usize) -> Result<ReadView, LvError> {
    room(b, flush)?;
    let r = root(b)?;

    let mut title = Line::new();
    let raw_t = m.title(note);
    if raw_t.is_empty() {
        let _ = write!(title, "Заметка {}", note + 1);
    } else {
        let _ = title.write_str(raw_t);
    }

    // Тап по заголовку включает маскировку под часы
    let hide = b.create(Class::Btn, r)?;
    b.size(hide, 300, 46)?;
    b.style(hide, Prop::Radius, 0, CIRCLE)?;
    b.style(hide, Prop::BorderWidth, 0, 0)?;
    b.style(hide, Prop::BgOpa, 0, 0)?;
    b.align(hide, Align::TopMid, 0, (stock::TITLE_Y - 4) as i16)?;
    b.events(hide, &[Ev::Clicked])?;
    let tl = b.create(Class::Label, hide)?;
    b.size(tl, 280, 38)?;
    b.long_mode(tl, LongMode::Dot)?;
    b.style(tl, Prop::TextColor, 0, ACCENT)?;
    b.text(tl, title.as_str())?;
    b.align(tl, Align::Center, 0, 0)?;

    let (chunk, total_pages) = model::page_of(m.body(note), page);
    let page = page.min(total_pages.saturating_sub(1));

    // Отдельный flush гарантирует, что chunk до 240 байт точно поместится в Batch
    flush(b)?;
    let body_lbl = label(b, r, chunk, MSG_W, 0, 96)?;
    b.style(body_lbl, Prop::TextFont, 0, F24 as i32)?;
    b.style(body_lbl, Prop::TextAlign, 0, 1)?;
    b.long_mode(body_lbl, LongMode::Wrap)?;

    let (mut prev, mut next) = (None, None);
    if total_pages > 1 {
        flush(b)?;
        let mut pg = Line::new();
        let _ = write!(pg, "{}/{}", page + 1, total_pages);
        let pl = label(b, r, pg.as_str(), 120, 0, 386)?;
        b.style(pl, Prop::TextFont, 0, F24 as i32)?;
        b.style(pl, Prop::TextColor, 0, GREY)?;
        if page > 0 {
            prev = Some(nav_btn(b, r, "<", -110, 372)?);
        }
        if page + 1 < total_pages {
            next = Some(nav_btn(b, r, ">", 110, 372)?);
        }
    }

    finish(b, r)?;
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

    fn run<T>(t: &mut Table, b: &mut Batch, build: impl FnOnce(&mut Batch, &mut Flush) -> Result<T, LvError>) -> T {
        let mut flush = |b: &mut Batch| -> Result<(), LvError> {
            assert_eq!(lvcmd::validate(b.bytes(), t, FONTS), Ok(()));
            for r in lvcmd::records(b.bytes()) {
                lvcmd::apply(t, &r.unwrap());
            }
            b.clear();
            Ok(())
        };
        let out = build(b, &mut flush).unwrap();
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
            theme(b)?;
            list_view(b, f, &m)
        });
        run(&mut t, &mut b, |b, _| leave(b, lv.root));

        let rv = run(&mut t, &mut b, |b, f| read_view(b, f, &m, 0, 0));
        run(&mut t, &mut b, |b, _| leave(b, rv.root));

        let cv = run(&mut t, &mut b, |b, f| clock_view(b, f, 12, 30, 0, 0));
        run(&mut t, &mut b, |b, _| leave(b, cv.root));
    }
}
