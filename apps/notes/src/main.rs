#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg_attr(not(target_os = "none"), allow(dead_code))]
mod config;
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
mod model;
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
mod screen;

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod device {
    use crate::model::{BLOB_MAX, Got, Model};
    use crate::screen::{self, ClockView, ListView, ReadView};
    use cmf_wp2_app::lv::{Batch, Lv, Obj, ROOT};
    use cmf_wp2_app::{Api, BUTTON, LV, MESSAGE, MSG_MAX, PAUSE, RESUME};
    use core::ptr::addr_of_mut;

    cmf_wp2_app::entry!(main);
    cmf_wp2_app::app_icon!();

    const CLICKED: i16 = 7;
    const TICK_MS: u32 = 15_000;

    static mut STORE: [u8; BLOB_MAX] = [0; BLOB_MAX];
    static mut MODEL: Model = Model::new();

    fn wall_min(api: &Api) -> i32 {
        api.time().map_or(0, |t| (t.year as i32) * 525_960 + (t.day as i32) * 1440 + (t.hour as i32) * 60 + (t.minute as i32))
    }

    fn hhmm(api: &Api) -> (u32, u32) {
        api.time().map_or((0, 0), |t| (t.hour as u32, t.minute as u32))
    }

    #[derive(Clone, Copy)]
    enum View {
        List(ListView),
        Read(ReadView),
        Clock(ClockView),
    }

    struct App {
        api: &'static Api,
        lv: Lv,
        b: Batch,
        model: &'static mut Model,
        view: View,
        clock_min: u32,
    }

    impl App {
        fn root(&self) -> Obj {
            match self.view {
                View::List(v) => v.root,
                View::Read(v) => v.root,
                View::Clock(v) => v.root,
            }
        }

        fn list(&mut self) {
            let lv = self.lv;
            let mut flush = |b: &mut Batch| b.submit(&lv);
            let old = self.root();
            let r = screen::leave(&mut self.b, old)
                .and_then(|_| screen::list_view(&mut self.b, &mut flush, self.model))
                .and_then(|v| self.b.submit(&lv).map(|_| v));
            match r {
                Ok(v) => self.view = View::List(v),
                Err(_) => self.b.clear(),
            }
        }

        fn read(&mut self, note: usize, page: usize) {
            let lv = self.lv;
            let mut flush = |b: &mut Batch| b.submit(&lv);
            let old = self.root();
            let r = screen::leave(&mut self.b, old)
                .map_err(|_| 0u8)
                .and_then(|_| self.b.submit(&lv).map_err(|_| 0u8))
                .and_then(|_| screen::read_view(&mut self.b, &mut flush, self.model, note, page))
                .and_then(|v| self.b.submit(&lv).map_err(|_| 6u8).map(|_| v));
            match r {
                Ok(v) => self.view = View::Read(v),
                Err(step) => {
                    self.b.clear();
                    self.model.set_ui_err(step);
                    self.view = View::List(ListView { root: ROOT, sync: ROOT, rows: [ROOT; crate::model::MAX_NOTES], n: 0 });
                    self.list();
                }
            }
        }

        fn clock(&mut self, note: usize, page: usize) {
            let (h, m) = hhmm(self.api);
            let lv = self.lv;
            let mut flush = |b: &mut Batch| b.submit(&lv);
            let old = self.root();
            let r = screen::leave(&mut self.b, old)
                .and_then(|_| screen::clock_view(&mut self.b, &mut flush, h, m, note, page))
                .and_then(|v| self.b.submit(&lv).map(|_| v));
            match r {
                Ok(v) => {
                    self.clock_min = h * 60 + m;
                    self.view = View::Clock(v);
                }
                Err(_) => self.b.clear(),
            }
        }

        fn save(&mut self) {
            let blob = unsafe { &mut *addr_of_mut!(STORE) };
            let n = self.model.save(blob);
            if n > 0 {
                self.api.save(&blob[..n]);
            }
        }

        fn sync_now(&mut self) {
            self.model.start_sync(self.api.now());
            if let View::List(_) = self.view {
                self.list();
            }
        }
    }

    fn main(api: &'static Api) -> i32 {
        let Some(lv) = api.lv() else { return -95 };
        let Some(mut b) = Batch::new() else { return -1 };
        if screen::fonts(&mut b).and_then(|_| b.submit(&lv)).is_err() {
            return 1;
        }
        if screen::theme(&mut b).and_then(|_| b.submit(&lv)).is_err() {
            return 2;
        }
        let model = unsafe { &mut *addr_of_mut!(MODEL) };
        let blob = unsafe { &mut *addr_of_mut!(STORE) };
        let n = api.load(blob);
        if n <= 0 || !model.load(&blob[..n as usize]) {
            model.load_demo();
        }
        if Model::configured() && model.fetched.is_none() {
            model.start_sync(api.now());
        }

        let placeholder = View::List(ListView { root: ROOT, sync: ROOT, rows: [ROOT; crate::model::MAX_NOTES], n: 0 });
        let mut app = App { api, lv, b, model, view: placeholder, clock_min: u32::MAX };
        api.own_back(true);
        app.list();

        let mut paused = false;
        let mut msg = [0u8; MSG_MAX];
        loop {
            if !paused {
                let was_silent = app.model.silent();
                if let Some(req) = app.model.poll(api.now()) {
                    let rc = api.send(&req) as i32;
                    if rc < 0 && rc != -11 {
                        app.model.set_ble_err(rc);
                        if let View::List(_) = app.view {
                            app.list();
                        }
                    }
                }
                if !was_silent && app.model.silent() {
                    if let View::List(_) = app.view {
                        app.list();
                    }
                }
                if let View::Clock(v) = app.view {
                    let (h, m) = hhmm(api);
                    if h * 60 + m != app.clock_min {
                        app.clock(v.note, v.page);
                    }
                }
            }

            let wait = if paused { u32::MAX } else { app.model.wait(api.now()).min(TICK_MS) };
            let e = api.event(wait);
            let Some(e) = e else { continue };
            match e.kind {
                BUTTON => match app.view {
                    View::Clock(v) => app.read(v.note, v.page),
                    View::Read(_) => app.list(),
                    View::List(_) => break,
                },
                PAUSE => paused = true,
                RESUME => paused = false,
                MESSAGE => {
                    while let Some(m) = api.recv(&mut msg) {
                        let blob = unsafe { &mut *addr_of_mut!(STORE) };
                        let got = app.model.reply(m, api.now(), wall_min(api), blob);
                        if got == Got::Saved {
                            app.save();
                        }
                        if got != Got::Nothing {
                            if let View::List(_) = app.view {
                                app.list();
                            }
                        }
                    }
                }
                LV if e.y == CLICKED && !paused => {
                    let h = e.x as u16;
                    match app.view {
                        View::List(v) => {
                            if h == v.sync.0 {
                                app.sync_now();
                            } else if let Some(idx) = v.rows[..v.n].iter().position(|r| r.0 == h) {
                                app.read(idx, 0);
                            }
                        }
                        View::Read(v) => {
                            if h == v.hide.0 {
                                app.clock(v.note, v.page);
                            } else if v.prev.is_some_and(|p| p.0 == h) {
                                app.read(v.note, v.page.saturating_sub(1));
                            } else if v.next.is_some_and(|nx| nx.0 == h) {
                                app.read(v.note, v.page + 1);
                            }
                        }
                        View::Clock(v) => {
                            if h == v.area.0 {
                                app.read(v.note, v.page);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        0
    }
}
