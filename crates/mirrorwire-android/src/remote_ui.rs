//! The remote-mode input of the Android viewer (Pen on, protocol 16): finger gestures (tap,
//! drag, long press = right click, two-finger drag = scroll), the key row and the soft
//! keyboard. The decisions live in `gesture.rs` and `softkeys.rs` (host-tested); this file only
//! reads egui's events, draws the row and sends the messages. **Only compiled for Android and
//! not run anywhere but on a phone** (HANDOFF lists what to check).

use crate::gesture::{Action, Classifier, Phase, Pt, Touch};
use crate::session::Status;
use crate::softkeys::{Input, KeyRow, Modifier, Out};
use eframe::egui;
use mirrorwire_proto::control::{Control, PointerPhase};
use mirrorwire_proto::input::{chunk_text, HidKey, PointerButton, ScrollSampler};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winit::platform::android::activity::AndroidApp;

/// Whether the touch that started last is a stylus (set by the winit pointer hook, which is
/// the only place the tool type is known). A stylus keeps the immediate pointer; only fingers
/// go through the gestures.
pub static LAST_TOUCH_IS_STYLUS: AtomicBool = AtomicBool::new(false);

/// Scroll messages at most this often (the presenter allows 60 per second).
const SCROLL_EVERY: Duration = Duration::from_millis(20);
/// One IME deletion asks for at most this many Backspaces.
const MAX_DELETE: usize = 32;
const ROW_BUTTON_H: f32 = 44.0;
const ROW_GAP: f32 = 6.0;

pub struct RemoteUi {
    app: AndroidApp,
    gestures: Classifier,
    scroll: ScrollSampler,
    last_scroll: Instant,
    row: KeyRow,
    /// The key row is shown (☰ "Key row").
    pub row_open: bool,
    soft_keyboard: bool,
    /// Touches that belong to the stylus path or began on the app's own buttons.
    pen_ids: Vec<u64>,
    ignored_ids: Vec<u64>,
    /// Left button pressed on the presenter by a finger, and where.
    pressed_at: Option<(u16, u16)>,
}

impl RemoteUi {
    pub fn new(app: AndroidApp) -> Self {
        Self {
            app,
            gestures: Classifier::default(),
            scroll: ScrollSampler::default(),
            last_scroll: Instant::now(),
            row: KeyRow::default(),
            row_open: false,
            soft_keyboard: false,
            pen_ids: Vec::new(),
            ignored_ids: Vec::new(),
            pressed_at: None,
        }
    }

    /// Pen off, or the view closed: let go of everything.
    pub fn reset(&mut self, status: &Status) {
        let acts = self.gestures.cancel();
        self.apply(acts, None, status);
        self.release_left(status);
        self.scroll.clear();
        self.row.clear();
        self.pen_ids.clear();
        self.ignored_ids.clear();
        if self.soft_keyboard {
            self.soft_keyboard = false;
            self.app.hide_soft_input(false);
        }
    }

    fn send(&self, status: &Status, c: Control) {
        if let Some(tx) = &status.control {
            let _ = tx.send(c);
        }
    }

    fn release_left(&mut self, status: &Status) {
        if let Some((x, y)) = self.pressed_at.take() {
            self.send(
                status,
                Control::Pointer {
                    phase: PointerPhase::Up,
                    button: PointerButton::Left,
                    x,
                    y,
                    pressure: None,
                },
            );
        }
    }

    fn pointer(
        &self,
        status: &Status,
        phase: PointerPhase,
        button: PointerButton,
        (x, y): (u16, u16),
    ) {
        self.send(
            status,
            Control::Pointer {
                phase,
                button,
                x,
                y,
                pressure: None,
            },
        );
    }

    fn apply(&mut self, acts: Vec<Action>, pic: Option<egui::Rect>, status: &Status) {
        let wire = |p: Pt| {
            let pic = pic?;
            mirrorwire_proto::control::pointer_in_rect(
                p.x,
                p.y,
                (pic.left(), pic.top(), pic.width(), pic.height()),
            )
        };
        for a in acts {
            match a {
                Action::Press(p) => {
                    if let Some(w) = wire(p) {
                        self.pressed_at = Some(w);
                        self.pointer(status, PointerPhase::Down, PointerButton::Left, w);
                    }
                }
                Action::MoveTo(p) => {
                    if let (Some(w), Some(_)) = (wire(p), self.pressed_at) {
                        self.pressed_at = Some(w);
                        self.pointer(status, PointerPhase::Move, PointerButton::Left, w);
                    }
                }
                Action::Release(p) => {
                    if self.pressed_at.is_some() {
                        let at = wire(p).or(self.pressed_at).unwrap_or_default();
                        self.pressed_at = None;
                        self.pointer(status, PointerPhase::Up, PointerButton::Left, at);
                    }
                }
                Action::RightClick(p) => {
                    if let Some(w) = wire(p) {
                        self.pointer(status, PointerPhase::Move, PointerButton::Left, w);
                        self.pointer(status, PointerPhase::Down, PointerButton::Right, w);
                        self.pointer(status, PointerPhase::Up, PointerButton::Right, w);
                    }
                }
                Action::Scroll { dx, dy } => self.scroll.push_points(dx, dy),
            }
        }
    }

    /// Fingers of this frame. `blocked` are the app's own controls (a touch that begins there
    /// is theirs). Returns true while a finger gesture owns the pointer, so the caller skips
    /// the stylus/mouse path.
    pub fn fingers(
        &mut self,
        ctx: &egui::Context,
        pic: Option<egui::Rect>,
        status: &Status,
        blocked: &[egui::Rect],
    ) -> bool {
        let (now, touches) = ctx.input(|i| {
            let touches: Vec<(u64, egui::TouchPhase, egui::Pos2)> = i
                .raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Touch { id, phase, pos, .. } => Some((id.0, *phase, *pos)),
                    _ => None,
                })
                .collect();
            (i.time, touches)
        });
        let mut owned = false;
        for (id, phase, pos) in touches {
            let ended = matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel);
            if phase == egui::TouchPhase::Start {
                if LAST_TOUCH_IS_STYLUS.load(Ordering::Relaxed) {
                    self.pen_ids.push(id);
                } else if pic.is_none_or(|p| !p.contains(pos))
                    || blocked.iter().any(|r| r.contains(pos))
                {
                    self.ignored_ids.push(id);
                }
            }
            if self.pen_ids.contains(&id) || self.ignored_ids.contains(&id) {
                if ended {
                    self.pen_ids.retain(|i| *i != id);
                    self.ignored_ids.retain(|i| *i != id);
                }
                continue;
            }
            owned = true;
            let phase = match phase {
                egui::TouchPhase::Start => Phase::Start,
                egui::TouchPhase::Move => Phase::Move,
                egui::TouchPhase::End => Phase::End,
                egui::TouchPhase::Cancel => Phase::Cancel,
            };
            let acts = self.gestures.touch(
                Touch {
                    id,
                    phase,
                    pos: Pt::new(pos.x, pos.y),
                },
                now,
            );
            self.apply(acts, pic, status);
        }
        let acts = self.gestures.tick(now);
        self.apply(acts, pic, status);
        if let Some(deadline) = self.gestures.deadline() {
            ctx.request_repaint_after(Duration::from_secs_f64((deadline - now).max(0.0) + 0.02));
        }
        if self.last_scroll.elapsed() >= SCROLL_EVERY {
            if let Some((dx, dy)) = self.scroll.take() {
                self.last_scroll = Instant::now();
                self.send(status, Control::Scroll { dx, dy });
            }
        }
        owned || (self.gestures.is_active() && self.pen_ids.is_empty())
    }

    /// Characters and editing keys of the soft (or a hardware) keyboard of this frame.
    pub fn keys(&mut self, ctx: &egui::Context, status: &Status) {
        let inputs: Vec<Input> = ctx.input(|i| {
            let mut v = Vec::new();
            for e in &i.raw.events {
                match e {
                    egui::Event::Text(s) => v.push(Input::Text(s.clone())),
                    egui::Event::Ime(egui::ImeEvent::Commit(s)) => v.push(Input::Text(s.clone())),
                    egui::Event::Ime(egui::ImeEvent::DeleteSurrounding {
                        before_chars,
                        after_chars,
                    }) => {
                        v.extend(
                            std::iter::repeat_n(
                                Input::Key(HidKey::BACKSPACE),
                                (*before_chars).min(MAX_DELETE),
                            )
                            .chain(std::iter::repeat_n(
                                Input::Key(HidKey::DELETE),
                                (*after_chars).min(MAX_DELETE),
                            )),
                        );
                    }
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => {
                        if let Some(k) = editing_key(*key) {
                            v.push(Input::Key(k));
                        }
                    }
                    _ => {}
                }
            }
            v
        });
        let out = self.row.plan(&inputs);
        self.send_out(status, out);
    }

    fn send_out(&self, status: &Status, out: Vec<Out>) {
        for o in out {
            match o {
                Out::Text(t) => {
                    for part in chunk_text(&t) {
                        self.send(status, Control::Text { text: part });
                    }
                }
                Out::Key { phase, key } => self.send(
                    status,
                    Control::Key {
                        phase,
                        usage: key.usage(),
                    },
                ),
            }
        }
    }

    /// The key row at the bottom of `rect`. Returns the rectangle it covers (empty when it is
    /// closed), so touches there are not the picture's and other buttons move up.
    pub fn row_ui(&mut self, ui: &mut egui::Ui, rect: egui::Rect, status: &Status) -> egui::Rect {
        let empty = egui::Rect::from_min_size(rect.left_bottom(), egui::vec2(0.0, 0.0));
        if !self.row_open {
            return empty;
        }
        // (label, key or modifier); the last one shows and hides the soft keyboard.
        enum Item {
            Key(HidKey),
            Mod(Modifier),
            Soft,
        }
        let items = [
            ("Esc", Item::Key(HidKey::ESCAPE)),
            ("Tab", Item::Key(HidKey::TAB)),
            ("Ctrl", Item::Mod(Modifier::Ctrl)),
            ("Alt", Item::Mod(Modifier::Alt)),
            ("Shift", Item::Mod(Modifier::Shift)),
            ("Left", Item::Key(HidKey::LEFT_ARROW)),
            ("Up", Item::Key(HidKey::UP_ARROW)),
            ("Down", Item::Key(HidKey::DOWN_ARROW)),
            ("Right", Item::Key(HidKey::RIGHT_ARROW)),
            ("Enter", Item::Key(HidKey::ENTER)),
            ("Bksp", Item::Key(HidKey::BACKSPACE)),
            ("Keyboard", Item::Soft),
        ];
        let avail = (rect.width() - 8.0).max(80.0);
        let cols = ((avail / 92.0).floor() as usize).clamp(1, items.len());
        let rows = items.len().div_ceil(cols);
        let w = (avail - ROW_GAP * (cols as f32 - 1.0)) / cols as f32;
        let total_h = rows as f32 * (ROW_BUTTON_H + ROW_GAP);
        let top = rect.bottom() - total_h - 2.0;
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.left(), top - 2.0),
            egui::pos2(rect.right(), rect.bottom()),
        );
        ui.painter()
            .rect_filled(strip, 0.0, egui::Color32::from_black_alpha(150));
        let mut inputs = Vec::new();
        for (n, (label, item)) in items.into_iter().enumerate() {
            let (r, c) = (n / cols, n % cols);
            let b = egui::Rect::from_min_size(
                egui::pos2(
                    rect.left() + 4.0 + c as f32 * (w + ROW_GAP),
                    top + r as f32 * (ROW_BUTTON_H + ROW_GAP),
                ),
                egui::vec2(w, ROW_BUTTON_H),
            );
            let armed = match &item {
                Item::Mod(m) => self.row.is_armed(*m),
                Item::Soft => self.soft_keyboard,
                Item::Key(_) => false,
            };
            let button = egui::Button::new(egui::RichText::new(label).size(18.0)).selected(armed);
            if ui.put(b, button).clicked() {
                match item {
                    Item::Key(k) => inputs.push(Input::Key(k)),
                    Item::Mod(m) => self.row.toggle(m),
                    Item::Soft => {
                        self.soft_keyboard = !self.soft_keyboard;
                        if self.soft_keyboard {
                            self.app.show_soft_input(false);
                        } else {
                            self.app.hide_soft_input(false);
                        }
                    }
                }
            }
        }
        let out = self.row.plan(&inputs);
        self.send_out(status, out);
        strip
    }
}

/// Editing keys of the soft keyboard as HID keys (the characters arrive as text).
fn editing_key(key: egui::Key) -> Option<HidKey> {
    Some(match key {
        egui::Key::Backspace => HidKey::BACKSPACE,
        egui::Key::Enter => HidKey::ENTER,
        egui::Key::Tab => HidKey::TAB,
        egui::Key::Escape => HidKey::ESCAPE,
        egui::Key::Delete => HidKey::DELETE,
        egui::Key::ArrowLeft => HidKey::LEFT_ARROW,
        egui::Key::ArrowRight => HidKey::RIGHT_ARROW,
        egui::Key::ArrowUp => HidKey::UP_ARROW,
        egui::Key::ArrowDown => HidKey::DOWN_ARROW,
        _ => return None,
    })
}
