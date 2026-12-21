// SPDX-License-Identifier: Apache-2.0

use bitbox_hal::ui::log::simulator::{Screen, set_observer};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::io::{self, Write};

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Accept,
    Reject,
}

#[derive(Clone, Copy)]
pub enum Prompt {
    Orientation,
    Confirm {
        longtouch: bool,
        accept_only: bool,
    },
    Entry {
        longtouch: bool,
        #[cfg(feature = "product-bitbox03")]
        keyboard: bool,
        can_cancel: bool,
    },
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
            Screen::EnterString { params, can_cancel } if params.wordlist.is_none() => {
                Self::Entry {
                    longtouch: params.longtouch,
                    #[cfg(feature = "product-bitbox03")]
                    keyboard: params.pin || params.passphrase,
                    can_cancel,
                }
            }
            _ => return None,
        })
    }

    fn actions(self) -> &'static [Action] {
        use Action::*;
        match self {
            Self::Orientation
            | Self::Confirm {
                accept_only: true, ..
            }
            | Self::Entry {
                can_cancel: false, ..
            } => &[Accept],
            _ => &[Accept, Reject],
        }
    }

    pub fn longtouch(self) -> bool {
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
}

#[derive(Clone, Copy)]
enum State {
    Idle,
    Ready(Prompt),
    #[cfg(not(feature = "product-bitbox03"))]
    Holding,
}

thread_local! {
    static CURRENT: Cell<State> = const { Cell::new(State::Idle) };
}

fn clear() {
    CURRENT.set(State::Idle);
}

#[cfg(not(feature = "product-bitbox03"))]
pub fn hold_until_close() {
    CURRENT.set(State::Holding);
}

#[cfg(not(feature = "product-bitbox03"))]
pub fn holding() -> bool {
    matches!(CURRENT.get(), State::Holding)
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum InputEvent<T> {
    Action { event: Action },
    Gesture(T),
}

impl<T> InputEvent<T> {
    pub fn gesture(self, resolve: impl FnOnce(Action, Prompt) -> T) -> Option<T> {
        match self {
            Self::Gesture(gesture) => Some(gesture),
            Self::Action { event } => {
                if let State::Ready(prompt) = CURRENT.get()
                    && prompt.actions().contains(&event)
                {
                    return Some(resolve(event, prompt));
                }
                tracing::warn!("Action unavailable on current screen");
                None
            }
        }
    }
}

#[derive(Serialize)]
struct Event<'a> {
    level: &'static str,
    #[serde(flatten)]
    screen: Screen<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions: Option<&'static [Action]>,
}

fn write_event(out: &mut impl Write, screen: Screen<'_>, prompt: Option<Prompt>) -> io::Result<()> {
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
    CURRENT.set(prompt.map_or(State::Idle, State::Ready));
    let menu = match screen {
        Screen::Menu { words } => words,
        _ => &[],
    };
    if !QUIET {
        let mut out = io::stdout().lock();
        let _ = write_event(&mut out, screen, prompt);
        for text in menu {
            let _ = write_event(&mut out, Screen::MenuItem { text }, None);
        }
    }
    match prompt {
        Some(Prompt::Orientation) | None => None,
        Some(_) => Some(clear),
    }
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
        write_event(&mut output, screen, prompt).unwrap();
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
        let dispatch = |event| InputEvent::Action { event }.gesture(|event, _| event);
        assert!(dispatch(Action::Reject).is_none());
        assert!(dispatch(Action::Accept).is_some());
        assert!(dispatch(Action::Accept).is_some());
        drop(screen);
        assert!(dispatch(Action::Accept).is_none());

        let _fee = log::total_fee("1 ETH", "0 ETH", true);
        log::status("Cancelled", false);
        assert!(matches!(CURRENT.get(), State::Idle));
    }
}
