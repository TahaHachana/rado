//! A page as a person sees and uses it: pictures of it as it changes, and their mouse and keyboard.

use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures::StreamExt;
use futures::stream::FuturesUnordered;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use crate::cdp::{input, page as cdp_page};
use crate::error::Result;
use crate::frame::Frame;
use crate::input::{CONTROL, META, key_defaults, mouse_defaults};
use crate::page::Page;
use crate::transport::{Session, TypedEventStream};

/// How good the pictures are, from 0 to 100. Text stays sharp, and they stay small.
const QUALITY: i64 = 85;

/// Pictures of a page, a new one whenever it looks different. They end with [`Pictures::stop`].
pub struct Pictures {
    session: Arc<dyn Session>,
    frames: TypedEventStream<cdp_page::ScreencastFrameEvent>,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pictures").finish_non_exhaustive()
    }
}

impl Pictures {
    /// Waits for the next picture, a JPEG file with a pixel for each of the viewport's. There are
    /// none any more after the page was closed. Nothing is lost when this is dropped.
    pub async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            let frame = self.frames.next().await?;
            // Chrome waits for this before it sends more than a few.
            let (session, session_id) = (self.session.clone(), frame.session_id);
            tokio::spawn(async move {
                let ack = cdp_page::ScreencastFrameAckParams { session_id };
                let _ = session.send(&ack).await;
            });
            if let Ok(picture) = BASE64_STANDARD.decode(&frame.data) {
                return Some(picture);
            }
        }
    }

    /// Has Chrome make no more of them.
    pub async fn stop(self) {
        // The page may be gone.
        let stop = cdp_page::StopScreencastParams::default();
        let _ = self.session.send(&stop).await;
    }
}

/// A picker that a page has open, of a `<select>` or a field for a colour or date.
#[derive(Debug, Clone)]
pub struct OpenPicker {
    page: Page,
    frame: Frame,
    /// `kind` is `list`, or the type of the field. A list has `options`, each with its `text`,
    /// `group`, `disabled` and `selected`, and a field its `value`, `min`, `max` and `step`. `box`
    /// is where it is in its frame: left, top, right and bottom.
    pub about: Value,
    /// Whether that frame is the page itself.
    pub is_in_main: bool,
}

/// How long Chrome may take to close a picker.
const CLOSING: Duration = Duration::from_secs(3);

impl OpenPicker {
    /// Closes it, after choosing the option with this number or this value, if there is one.
    pub async fn close(&self, chosen: Option<&Value>) -> Result<()> {
        // As a person closes it. What is chosen comes after that, or it would be put back.
        // One that just opened does not hear it yet.
        let since = Instant::now();
        while since.elapsed() < CLOSING && self.page.open_picker().await?.is_some() {
            self.page.keyboard().press("Escape").await?;
            for _ in 0..10 {
                if self.page.open_picker().await?.is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        let chosen = chosen.unwrap_or(&Value::Null);
        let script = format!("({})({chosen})", include_str!("live/choose.js"));
        self.frame.evaluate_for_person(&script).await?;
        Ok(())
    }
}

/// Something that a person did in a page. Places are CSS pixels in the viewport, and `modifiers`
/// are those held, as a CDP bitmask (Alt=1, Control=2, Meta=4, Shift=8).
#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Act {
    /// The mouse was moved. `buttons` are those held, as in the DOM.
    Move {
        x: f64,
        y: f64,
        buttons: i64,
        modifiers: i64,
    },
    /// A button of the mouse, numbered as in the DOM, was pressed.
    Down {
        x: f64,
        y: f64,
        button: i64,
        buttons: i64,
        count: i64,
        modifiers: i64,
    },
    /// It was released.
    Up {
        x: f64,
        y: f64,
        button: i64,
        buttons: i64,
        count: i64,
        modifiers: i64,
    },
    /// The wheel was turned, by so many pixels.
    Wheel {
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
        modifiers: i64,
    },
    /// A key was pressed or released, with the names and numbers it has in the DOM.
    Key {
        is_down: bool,
        key: String,
        code: String,
        key_code: i64,
        location: i64,
        is_repeat: bool,
        modifiers: i64,
    },
    /// Text that an input method is not finished with, instead of what it had before.
    Compose { text: String },
    /// Text that is entered in another way than with keys. It ends what an input method did.
    Insert { text: String },
    /// Something else is done now, see [`Act::turn`].
    #[serde(skip)]
    Turn(Turn),
}

/// The place of something else among the acts.
#[derive(Debug)]
pub struct Turn {
    come: oneshot::Sender<()>,
    over: oneshot::Receiver<()>,
}

/// Holds up the acts after a [`Turn`] once it has come, until this is dropped.
#[derive(Debug)]
pub struct Taken {
    come: oneshot::Receiver<()>,
    _over: oneshot::Sender<()>,
}

impl Act {
    /// For what is no act, but must be done after those before it and before those after it, such
    /// as [`Page::paste`].
    pub fn turn() -> (Self, Taken) {
        let (come, comes) = oneshot::channel();
        let (over, is_over) = oneshot::channel();
        let turn = Turn {
            come,
            over: is_over,
        };
        let taken = Taken {
            come: comes,
            _over: over,
        };
        (Self::Turn(turn), taken)
    }
}

impl Taken {
    /// Waits for what comes before. A page that does not answer is not waited for long.
    pub async fn comes(&mut self) {
        // An error means that the page is not followed any more.
        let _ = tokio::time::timeout(TURN, &mut self.come).await;
    }
}

impl Page {
    /// Starts to make pictures of the page. It must be in front, since Chrome draws no others.
    pub async fn pictures(&self) -> Result<Pictures> {
        self.ensure_open()?;
        let session = self.inner.session.clone();
        let frames = session.events();
        let start = cdp_page::StartScreencastParams {
            format: Some(cdp_page::StartScreencastParamsFormat::Jpeg),
            quality: Some(QUALITY),
            // Or the last picture could be of how the page was a moment before.
            send_last_frame: Some(true),
            ..Default::default()
        };
        session.send(&start).await?;
        Ok(Pictures { session, frames })
    }

    /// Puts the page before others in its window.
    pub async fn bring_to_front(&self) -> Result<()> {
        let front = cdp_page::BringToFrontParams::default();
        self.inner.session.send(&front).await?;
        Ok(())
    }

    /// Does what a person does, in that order, until there is no more to come. Pages can take their
    /// time over it, so nothing waits for the page but further moves of the mouse, which are then
    /// done as one. `opens` is called after what can open a picker, see [`Page::open_picker`].
    pub async fn follow(&self, acts: &mut UnboundedReceiver<Act>, opens: impl Fn()) {
        let session = self.inner.session.clone();
        let mut drags = session.events::<input::DragInterceptedEvent>();
        // Chrome would leave drags to the desktop, and there is none.
        let intercept = |enabled| input::SetInterceptDragsParams { enabled };
        let _ = session.send(&intercept(true)).await;
        let mut hand = Hand {
            session: session.clone(),
            flying: FuturesUnordered::new(),
            is_moving: false,
            clicking: 0,
            may_open: false,
            held: None,
            at: (0.0, 0.0),
            buttons: 0,
            dragged: None,
        };
        loop {
            tokio::select! {
                biased;
                Some(drag) = drags.next() => hand.drag(drag.data).await,
                Some(sent) = hand.flying.next(), if !hand.flying.is_empty() => {
                    hand.landed(sent);
                    if !hand.is_moving && let Some(act) = hand.held.take() {
                        hand.act(act).await;
                    }
                }
                act = acts.recv() => match act {
                    Some(act) => hand.act(act).await,
                    None => break,
                },
            }
            if std::mem::take(&mut hand.may_open) {
                opens();
            }
        }
        let _ = session.send(&intercept(false)).await;
    }

    /// Copies or cuts what is selected, as a person does, and returns it.
    pub async fn take_selected(&self, cut: bool) -> Result<String> {
        let script = include_str!("live/copy.js");
        let name = if cut { "cut" } else { "copy" };
        let frame = self.focused_frame().await;
        let script = format!("({script})({name:?})");
        let taken = frame.evaluate_for_person(&script).await?;
        Ok(taken.as_str().unwrap_or_default().to_owned())
    }

    /// Pastes text as a person does: the page can take it itself.
    pub async fn paste(&self, text: &str) -> Result<()> {
        let script = include_str!("live/paste.js");
        let frame = self.focused_frame().await;
        let script = format!("({script})({})", Value::from(text));
        let is_taken = frame.evaluate_for_person(&script).await?;
        if is_taken != true {
            self.keyboard().insert_text(text).await?;
        }
        Ok(())
    }

    /// The list or other picker that is open in the page, if there is one. Chrome draws it outside of
    /// the page, so it is in no picture.
    pub async fn open_picker(&self) -> Result<Option<OpenPicker>> {
        let frame = self.focused_frame().await;
        let script = format!("({})()", include_str!("live/picker.js"));
        let about: Value = frame.evaluate(&script).await?;
        let is_in_main = frame.id() == self.main_frame().id();
        Ok((!about.is_null()).then_some(OpenPicker {
            page: self.clone(),
            frame,
            about,
            is_in_main,
        }))
    }

    /// The frame that gets the keyboard.
    async fn focused_frame(&self) -> Frame {
        let script = "document.hasFocus() && !/^I?FRAME$/.test(document.activeElement?.tagName)";
        let main = self.main_frame();
        for frame in self.frames() {
            if frame.id() != main.id() && matches!(frame.evaluate(script).await, Ok(true)) {
                return frame;
            }
        }
        main
    }
}

type Flying = Pin<Box<dyn Future<Output = Sent> + Send>>;

/// How long what is typed waits for a click before it, which can change what has the focus.
const FOCUS: Duration = Duration::from_millis(500);

/// The longest that acts wait for something else, and that for them.
const TURN: Duration = Duration::from_secs(2);

/// A kind of command that Chrome did not answer yet.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    /// A move, or a turn of the wheel.
    Move,
    /// A press or release of a button of the mouse.
    Button,
    /// A press of a key that can open a picker.
    Key,
    Other,
}

/// The mouse and keyboard of a person in a page.
struct Hand {
    session: Arc<dyn Session>,
    /// What Chrome did not answer yet.
    flying: FuturesUnordered<Flying>,
    is_moving: bool,
    /// How many of those are of buttons.
    clicking: usize,
    /// Whether a picker can be open since.
    may_open: bool,
    /// What comes after that.
    held: Option<Act>,
    at: (f64, f64),
    buttons: i64,
    /// What is dragged, if the page has something that can be.
    dragged: Option<input::DragData>,
}

impl Hand {
    async fn act(&mut self, act: Act) {
        let is_move = matches!(act, Act::Move { .. } | Act::Wheel { .. });
        if is_move && self.is_moving {
            let Some(before) = self.held.take() else {
                self.held = Some(act);
                return;
            };
            match together(before, act) {
                Ok(both) => self.held = Some(both),
                Err(both) => {
                    let (before, act) = *both;
                    self.send(before).await;
                    self.held = Some(act);
                }
            }
            return;
        }
        if let Some(before) = self.held.take() {
            self.send(before).await;
        }
        if let Act::Turn(turn) = act {
            let done = async {
                while let Some(sent) = self.flying.next().await {
                    self.landed(sent);
                }
            };
            let _ = tokio::time::timeout(FOCUS, done).await;
            if turn.come.send(()).is_ok() {
                let _ = tokio::time::timeout(TURN, turn.over).await;
            }
            return;
        }
        if matches!(
            act,
            Act::Key { .. } | Act::Compose { .. } | Act::Insert { .. }
        ) {
            let clicked = async {
                while self.clicking > 0
                    && let Some(sent) = self.flying.next().await
                {
                    self.landed(sent);
                }
            };
            let _ = tokio::time::timeout(FOCUS, clicked).await;
        }
        self.send(act).await;
    }

    /// Chrome answered a command.
    fn landed(&mut self, sent: Sent) {
        match sent {
            Sent::Move => self.is_moving = false,
            Sent::Button => {
                self.clicking -= 1;
                self.may_open = true;
            }
            Sent::Key => self.may_open = true,
            Sent::Other => {}
        }
    }

    async fn send(&mut self, act: Act) {
        use input::DispatchMouseEventParamsType::{
            MouseMoved, MousePressed, MouseReleased, MouseWheel,
        };
        match act {
            Act::Move {
                x,
                y,
                buttons,
                modifiers,
            } => {
                self.at = (x, y);
                self.buttons = buttons;
                self.is_moving = true;
                if self.dragged.is_some() {
                    return self.move_dragged(modifiers).await;
                }
                let held = [0, 2, 1].into_iter().find(|n| buttons & bit(*n) != 0);
                let params = input::DispatchMouseEventParams {
                    r#type: MouseMoved,
                    x,
                    y,
                    button: held.map(button_of),
                    buttons: Some(buttons),
                    modifiers: Some(modifiers),
                    ..mouse_defaults()
                };
                self.fly(params, Sent::Move).await;
            }
            Act::Down {
                x,
                y,
                button,
                buttons,
                count,
                modifiers,
            }
            | Act::Up {
                x,
                y,
                button,
                buttons,
                count,
                modifiers,
            } => {
                let is_down = matches!(act, Act::Down { .. });
                self.at = (x, y);
                self.buttons = buttons;
                if !is_down && let Some(data) = self.dragged.take() {
                    self.drop(data, modifiers).await;
                }
                let params = input::DispatchMouseEventParams {
                    r#type: if is_down { MousePressed } else { MouseReleased },
                    x,
                    y,
                    button: Some(button_of(button)),
                    buttons: Some(buttons),
                    click_count: Some(count.max(1)),
                    modifiers: Some(modifiers),
                    ..mouse_defaults()
                };
                self.fly(params, Sent::Button).await;
            }
            Act::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
            } => {
                self.is_moving = true;
                let params = input::DispatchMouseEventParams {
                    r#type: MouseWheel,
                    x,
                    y,
                    delta_x: Some(delta_x),
                    delta_y: Some(delta_y),
                    modifiers: Some(modifiers),
                    ..mouse_defaults()
                };
                self.fly(params, Sent::Move).await;
            }
            Act::Key {
                is_down,
                ref key,
                modifiers,
                ..
            } => {
                if is_down
                    && key == "Escape"
                    && let Some(data) = self.dragged.take()
                {
                    let cancel = input::DispatchDragEventParamsType::DragCancel;
                    return self.dispatch_drag(cancel, data, modifiers).await;
                }
                let opens = [" ", "Enter", "ArrowDown", "ArrowUp", "F4"].contains(&key.as_str());
                let sent = if opens { Sent::Key } else { Sent::Other };
                self.fly(key_event(act), sent).await;
            }
            Act::Compose { text } => {
                // The caret is after what was typed, counted as the DOM does.
                let end = text.encode_utf16().count() as i64;
                let params = input::ImeSetCompositionParams {
                    text,
                    selection_start: end,
                    selection_end: end,
                    replacement_start: None,
                    replacement_end: None,
                };
                self.fly(params, Sent::Other).await;
            }
            // It was done before this.
            Act::Turn(_) => {}
            Act::Insert { text } => {
                self.fly(input::InsertTextParams { text }, Sent::Other)
                    .await
            }
        }
    }

    /// Sends a command, and leaves its answer for later.
    async fn fly<C: crate::Command + Send + Sync + 'static>(&mut self, command: C, kind: Sent) {
        let session = self.session.clone();
        let mut sent: Flying = Box::pin(async move {
            // The page may be gone, and there is nobody to tell.
            let _ = session.send(&command).await;
            kind
        });
        self.clicking += usize::from(kind == Sent::Button);
        // It is on its way once this was polled, so those after it are behind it.
        if futures::poll!(&mut sent).is_ready() {
            self.landed(kind);
        } else {
            self.flying.push(sent);
        }
    }

    /// The page has something to drag.
    async fn drag(&mut self, data: input::DragData) {
        let enter = input::DispatchDragEventParamsType::DragEnter;
        self.dispatch_drag(enter, data.clone(), 0).await;
        if self.buttons == 0 {
            // It was let go already.
            self.drop(data, 0).await;
        } else {
            self.dragged = Some(data);
        }
    }

    async fn move_dragged(&mut self, modifiers: i64) {
        if let Some(data) = self.dragged.clone() {
            let over = input::DispatchDragEventParamsType::DragOver;
            self.dispatch_drag(over, data, modifiers).await;
        }
    }

    async fn drop(&mut self, data: input::DragData, modifiers: i64) {
        use input::DispatchDragEventParamsType::{DragOver, Drop};
        // Where it is let go decides whether it can be.
        self.dispatch_drag(DragOver, data.clone(), modifiers).await;
        self.dispatch_drag(Drop, data, modifiers).await;
    }

    async fn dispatch_drag(
        &mut self,
        kind: input::DispatchDragEventParamsType,
        data: input::DragData,
        modifiers: i64,
    ) {
        let sent = match kind {
            input::DispatchDragEventParamsType::DragOver => Sent::Move,
            _ => Sent::Other,
        };
        let params = input::DispatchDragEventParams {
            r#type: kind,
            x: self.at.0,
            y: self.at.1,
            data,
            modifiers: Some(modifiers),
        };
        self.fly(params, sent).await;
    }
}

/// Two moves, or turns of the wheel, as one.
fn together(before: Act, after: Act) -> std::result::Result<Act, Box<(Act, Act)>> {
    match (before, after) {
        (Act::Move { buttons: held, .. }, after @ Act::Move { buttons, .. }) if held == buttons => {
            Ok(after)
        }
        (
            Act::Wheel {
                delta_x: more_x,
                delta_y: more_y,
                modifiers: held,
                ..
            },
            Act::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
            },
        ) if held == modifiers => Ok(Act::Wheel {
            x,
            y,
            delta_x: delta_x + more_x,
            delta_y: delta_y + more_y,
            modifiers,
        }),
        both => Err(Box::new(both)),
    }
}

fn button_of(number: i64) -> input::MouseButton {
    match number {
        1 => input::MouseButton::Middle,
        2 => input::MouseButton::Right,
        3 => input::MouseButton::Back,
        4 => input::MouseButton::Forward,
        _ => input::MouseButton::Left,
    }
}

/// The bit of a button in the DOM's `buttons`.
fn bit(button: i64) -> i64 {
    match button {
        0 => 1,
        1 => 4,
        _ => 2,
    }
}

fn key_event(act: Act) -> input::DispatchKeyEventParams {
    use input::DispatchKeyEventParamsType::{KeyDown, KeyUp, RawKeyDown};
    let Act::Key {
        is_down,
        key,
        code,
        key_code,
        location,
        is_repeat,
        modifiers,
    } = act
    else {
        return key_defaults();
    };
    let is_mac = cfg!(target_os = "macos");
    // On a Mac, Alt is for more characters.
    let ignores = CONTROL | META | if is_mac { 0 } else { crate::input::ALT };
    let text = match key.as_str() {
        _ if !is_down || modifiers & i64::from(ignores) != 0 => None,
        "Enter" => Some("\r".to_owned()),
        key if key.chars().count() == 1 => Some(key.to_owned()),
        _ => None,
    };
    // Elsewhere the page's engine knows these keys itself.
    let command = match key.to_lowercase().as_str() {
        _ if !is_mac || !is_down || modifiers & i64::from(META) == 0 => None,
        "a" => Some("selectAll"),
        "z" if key == "Z" => Some("redo"),
        "z" => Some("undo"),
        _ => None,
    };
    input::DispatchKeyEventParams {
        r#type: match (is_down, &text) {
            (false, _) => KeyUp,
            (true, Some(_)) => KeyDown,
            (true, None) => RawKeyDown,
        },
        modifiers: Some(modifiers),
        unmodified_text: text.clone(),
        text,
        code: Some(code),
        key: Some(key),
        windows_virtual_key_code: Some(key_code),
        auto_repeat: Some(is_repeat),
        is_keypad: Some(location == 3),
        location: Some(location),
        commands: command.map(|command| vec![command.to_owned()]),
        ..key_defaults()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Whether both become one, that is `expected`.
    fn become_one(before: Act, after: Act, expected: Act) -> bool {
        let both = together(before, after).expect("they become one");
        format!("{both:?}") == format!("{expected:?}")
    }

    fn wheel(x: f64, delta_y: f64) -> Act {
        Act::Wheel {
            x,
            y: 0.0,
            delta_x: 0.0,
            delta_y,
            modifiers: 0,
        }
    }

    fn moved(x: f64, buttons: i64) -> Act {
        Act::Move {
            x,
            y: 0.0,
            buttons,
            modifiers: 0,
        }
    }

    #[test]
    fn edt_11_moves_that_wait_become_one() {
        assert!(become_one(moved(1.0, 0), moved(2.0, 0), moved(2.0, 0)));
        assert!(become_one(
            wheel(1.0, 5.0),
            wheel(2.0, 7.0),
            wheel(2.0, 12.0)
        ));
        assert!(together(moved(1.0, 0), moved(2.0, 1)).is_err());
        assert!(together(moved(1.0, 0), wheel(2.0, 1.0)).is_err());
    }

    #[test]
    fn edt_11_keys_have_the_text_of_the_persons_keyboard() {
        let event = |key: &str, modifiers: u32| {
            let act = json!({
                "kind": "key", "isDown": true, "key": key, "code": "KeyA", "keyCode": 65,
                "location": 0, "isRepeat": false, "modifiers": modifiers,
            });
            key_event(serde_json::from_value(act).unwrap())
        };
        assert_eq!(event("ä", 0).text.as_deref(), Some("ä"));
        assert_eq!(event("Enter", 0).text.as_deref(), Some("\r"));
        for silent in [event("a", CONTROL), event("ArrowUp", 0), event("Dead", 0)] {
            assert_eq!(silent.text, None);
            assert_eq!(silent.r#type, input::DispatchKeyEventParamsType::RawKeyDown);
        }
    }
}
