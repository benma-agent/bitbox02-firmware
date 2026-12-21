// SPDX-License-Identifier: Apache-2.0

use crate::backend::Gesture;
use crate::input_socket::InputSocket;
use crate::keyboard::Keyboard;
use bitbox_hal::ui::log::simulator::{Screen, set_observer};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, Write};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Choice {
    Left,
    Middle,
    Right,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Accept {},
    Reject {},
    Choose { value: Choice },
    Select { index: usize },
    Input { value: String },
}

pub enum Prompt {
    Orientation,
    Confirm {
        longtouch: bool,
        accept_only: bool,
    },
    Entry {
        longtouch: bool,
        keyboard: Keyboard,
        can_cancel: bool,
    },
    Choice([bool; 3]),
    Menu(usize),
    ShowMnemonic(usize),
    Quiz(usize),
}

impl Prompt {
    fn from_screen(screen: &Screen<'_>) -> Option<Self> {
        Some(match *screen {
            Screen::OrientationReady => Self::Orientation,
            Screen::Confirm {
                longtouch,
                accept_only,
                ..
            } => Self::Confirm {
                longtouch,
                accept_only,
            },
            Screen::TotalFee { longtouch, .. } => Self::Confirm {
                longtouch,
                accept_only: false,
            },
            Screen::Recipient { .. } | Screen::Swap { .. } => Self::Confirm {
                longtouch: false,
                accept_only: false,
            },
            Screen::EnterString {
                params,
                can_cancel,
                preset_len,
            } => Self::Entry {
                longtouch: params.longtouch,
                keyboard: Keyboard::new(params, preset_len),
                can_cancel,
            },
            Screen::TrinaryChoice {
                left,
                middle,
                right,
                ..
            } => Self::Choice([left, middle, right].map(|s| !s.is_empty())),
            Screen::Menu { items, .. } => Self::Menu(items.len()),
            Screen::ShowMnemonic { words } => {
                Self::ShowMnemonic(words.split_ascii_whitespace().count())
            }
            Screen::QuizMnemonicWord { choices } => {
                Self::Quiz(choices.split_ascii_whitespace().count())
            }
            _ => return None,
        })
    }

    fn actions(&self) -> &'static [&'static str] {
        match self {
            Self::Choice(_) => &["choose"],
            Self::Menu(_) | Self::Quiz(_) => &["select"],
            Self::Orientation
            | Self::ShowMnemonic(_)
            | Self::Confirm {
                accept_only: true, ..
            } => &["accept"],
            Self::Confirm { .. } => &["accept", "reject"],
            Self::Entry {
                keyboard: Keyboard::Wordlist { .. },
                ..
            } => &["input"],
            Self::Entry {
                can_cancel: false, ..
            } => &["accept", "input"],
            Self::Entry { .. } => &["accept", "reject", "input"],
        }
    }

    pub fn longtouch(&self) -> bool {
        matches!(
            self,
            Self::Confirm {
                longtouch: true,
                ..
            } | Self::Entry {
                longtouch: true,
                ..
            }
        )
    }

    fn gestures(&self, action: Action) -> Option<VecDeque<Gesture>> {
        let mut taps = VecDeque::new();
        match (self, action) {
            (Self::Choice(available), Action::Choose { value }) if available[value as usize] => {
                taps.push_back(Gesture::choose(value as usize, *available)?);
            }
            (Self::Menu(len), Action::Select { index }) if index < *len => {
                Gesture::menu(index, &mut taps)
            }
            (Self::Quiz(len), Action::Select { index }) if index < *len => {
                Gesture::quiz(index, &mut taps)?
            }
            (Self::ShowMnemonic(len), Action::Accept {}) => Gesture::review(*len, &mut taps),
            (Self::Entry { keyboard, .. }, Action::Input { value }) => {
                keyboard.input(&value, &mut taps)?;
                taps.push_back(Gesture::accept(self));
            }
            (_, Action::Accept {}) if self.actions().contains(&"accept") => {
                taps.push_back(Gesture::accept(self))
            }
            (_, Action::Reject {}) if self.actions().contains(&"reject") => {
                taps.push_back(Gesture::reject(self))
            }
            _ => return None,
        }
        Some(taps)
    }
}

enum State {
    Idle,
    Ready(Prompt, VecDeque<Gesture>),
    #[cfg(not(feature = "product-bitbox03"))]
    Holding,
}

thread_local! {
    static CURRENT: RefCell<State> = const { RefCell::new(State::Idle) };
}

fn clear() {
    CURRENT.replace(State::Idle);
}

#[cfg(not(feature = "product-bitbox03"))]
pub fn hold_until_close() {
    CURRENT.replace(State::Holding);
}

#[cfg(not(feature = "product-bitbox03"))]
pub fn holding() -> bool {
    CURRENT.with_borrow(|state| matches!(state, State::Holding))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum InputEvent {
    Action(Action),
    Gesture(Gesture),
}

fn resolve(event: InputEvent) -> Option<Gesture> {
    match event {
        InputEvent::Gesture(gesture) => Some(gesture),
        InputEvent::Action(action) => CURRENT.with_borrow_mut(|state| {
            if let State::Ready(prompt, pending) = state
                && let Some(taps) = prompt.gestures(action)
            {
                *pending = taps;
                return pending.pop_front();
            }
            tracing::warn!("Invalid or unavailable action on current screen");
            None
        }),
    }
}

pub fn pending() -> bool {
    CURRENT.with_borrow(|state| matches!(state, State::Ready(_, taps) if !taps.is_empty()))
}

#[cfg(feature = "product-bitbox03")]
pub fn cancel_pending() {
    CURRENT.with_borrow_mut(|state| {
        if let State::Ready(_, taps) = state {
            taps.clear();
        }
    });
}

pub fn next_gesture(socket: &mut InputSocket) -> io::Result<Option<Gesture>> {
    // Drop any remaining gestures with their prompt if the workflow is interrupted.
    let queued = CURRENT.with_borrow_mut(|state| match state {
        State::Ready(_, pending) => pending.pop_front(),
        _ => None,
    });
    if queued.is_some() {
        return Ok(queued);
    }
    Ok(socket.poll::<InputEvent>()?.and_then(resolve))
}

#[derive(Serialize)]
struct Event<'a> {
    level: &'static str,
    #[serde(flatten)]
    screen: Screen<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions: Option<&'static [&'static str]>,
}

fn write_event(
    out: &mut impl Write,
    screen: Screen<'_>,
    prompt: Option<&Prompt>,
) -> io::Result<()> {
    let event = Event {
        level: "INFO",
        screen,
        actions: prompt.map(Prompt::actions),
    };
    serde_json::to_writer(&mut *out, &event)?;
    writeln!(out)
}

fn observe<const QUIET: bool>(screen: Screen<'_>) -> Option<fn()> {
    // Orientation becomes actionable from a callback, but lives until the startup future returns.
    if matches!(screen, Screen::Orientation) {
        return Some(clear);
    }
    let prompt = Prompt::from_screen(&screen);
    let needs_cleanup = !matches!(prompt, Some(Prompt::Orientation) | None);
    if !QUIET {
        let _ = write_event(&mut io::stdout().lock(), screen, prompt.as_ref());
    }
    CURRENT.replace(match prompt {
        Some(prompt) => State::Ready(prompt, VecDeque::new()),
        None => State::Idle,
    });
    needs_cleanup.then_some(clear)
}

pub fn init(quiet: bool) {
    set_observer(if quiet {
        observe::<true>
    } else {
        observe::<false>
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitbox_hal::ui::{ConfirmParams, log};

    fn send(json: &str) -> Option<Gesture> {
        resolve(serde_json::from_str(json).unwrap())
    }

    #[test]
    fn test_select() {
        init(true);
        let menu = log::menu(None, &["first", "second"]);
        assert!(send(r#"{"event":"accept"}"#).is_none());
        assert!(send(r#"{"event":"select","index":2}"#).is_none());
        assert!(!pending());
        assert!(send(r#"{"event":"select","index":1}"#).is_some());
        assert!(pending());
        drop(menu);
        assert!(!pending());
        assert!(send(r#"{"event":"select","index":0}"#).is_none());
    }

    #[test]
    fn test_choose_missing_option() {
        init(true);
        let _choice = log::choice("How many?", Some("12"), None, Some("24"));
        assert!(send(r#"{"event":"choose","value":"middle"}"#).is_none());
        assert!(
            serde_json::from_str::<InputEvent>(r#"{"event":"choose","value":"other"}"#).is_err()
        );
    }

    #[test]
    fn test_input_restricted_wordlist() {
        use bitbox_hal::ui::{CanCancel, EnterStringParams};

        init(true);
        let params = EnterStringParams {
            wordlist: Some(&[0, 1]),
            ..Default::default()
        };
        let _entry = log::enter_string(&params, CanCancel::Yes, "");
        assert!(send(r#"{"event":"accept"}"#).is_none());
        assert!(send(r#"{"event":"input","value":"aban"}"#).is_none());
        assert!(send(r#"{"event":"input","value":"able"}"#).is_none());
        assert!(!pending());
        assert!(send(r#"{"event":"input","value":"abandon"}"#).is_some());
        assert!(pending());
    }

    #[test]
    fn test_screen_json() {
        let screen = Screen::Confirm {
            title: "Verify",
            body: "line 1\nline 2",
            longtouch: true,
            accept_only: false,
        };
        let prompt = Prompt::from_screen(&screen);
        let mut output = Vec::new();
        write_event(&mut output, screen, prompt.as_ref()).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output).unwrap(),
            serde_json::json!({
                "level": "INFO", "screen": "confirm", "title": "Verify",
                "body": "line 1\nline 2", "actions": ["accept", "reject"]
            })
        );
    }

    #[test]
    fn test_actions_quiet() {
        init(true);
        let screen = log::confirm(&ConfirmParams {
            accept_only: true,
            ..Default::default()
        });
        assert!(send(r#"{"event":"reject"}"#).is_none());
        assert!(send(r#"{"event":"accept"}"#).is_some());
        assert!(send(r#"{"event":"accept"}"#).is_some());
        drop(screen);
        assert!(send(r#"{"event":"accept"}"#).is_none());

        let _fee = log::total_fee("1 ETH", "0 ETH", true);
        log::status("Cancelled", false);
        assert!(CURRENT.with_borrow(|state| matches!(state, State::Idle)));
    }
}
