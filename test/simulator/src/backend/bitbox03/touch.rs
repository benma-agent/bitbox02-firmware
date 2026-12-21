// SPDX-License-Identifier: Apache-2.0

use super::{SCREEN_HEIGHT, SCREEN_WIDTH, TouchScreenEvent};
use crate::actions::Prompt;
use crate::input_socket::InputSocket;
use crate::keyboard::Keyboard;
use bitbox_lvgl::{ButtonmatrixExt, LvDisplay, LvObj, ObjExt, class};
use bitbox03::ui::keyboard::{CHILD_INDEX_CAPSLOCK, CHILD_INDEX_SPACE, CHILD_INDEX_SYMBOLS};
use serde::Deserialize;
use std::collections::VecDeque;
use std::io;

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Gesture {
    Tap {
        x: i32,
        y: i32,
    },
    Touch {
        x: i32,
        y: i32,
        pressed: bool,
    },
    #[serde(skip)]
    SlideToConfirm,
    #[serde(skip)]
    Key(u8),
}

fn screen() -> Option<LvObj> {
    let screen = LvDisplay::get_default()?.screen_active()?;
    screen.update_layout();
    Some(screen)
}

impl Gesture {
    const CONFIRM: Self = Self::Tap { x: 370, y: 725 };

    fn center(button: LvObj) -> Self {
        let (left, top, right, bottom) = button.get_coords();
        Self::Tap {
            x: (left + right) / 2,
            y: (top + bottom) / 2,
        }
    }

    fn has_keyboard(prompt: &Prompt) -> bool {
        matches!(
            prompt,
            Prompt::Entry {
                keyboard: Keyboard::Pin | Keyboard::Passphrase,
                ..
            }
        )
    }

    pub fn accept(prompt: &Prompt) -> Self {
        if prompt.longtouch() && !Self::has_keyboard(prompt) {
            Self::SlideToConfirm
        } else {
            Self::CONFIRM
        }
    }

    pub fn reject(prompt: &Prompt) -> Self {
        if prompt.longtouch() || Self::has_keyboard(prompt) {
            Self::Tap { x: 450, y: 30 }
        } else {
            Self::backspace()
        }
    }

    pub fn backspace() -> Self {
        Self::Tap { x: 90, y: 725 }
    }

    pub fn choose(slot: usize, available: [bool; 3]) -> Option<Self> {
        let button = available[..slot].iter().filter(|&&present| present).count();
        Some(Self::center(screen()?.child(1)?.child(button as i32)?))
    }

    pub fn menu(index: usize, taps: &mut VecDeque<Self>) {
        taps.extend(std::iter::repeat_n(Self::Tap { x: 360, y: 620 }, index));
        taps.push_back(Self::CONFIRM);
    }

    pub fn quiz(index: usize, taps: &mut VecDeque<Self>) -> Option<()> {
        // Candidates wrap across rows according to the widths of the words.
        taps.push_back(Self::center(screen()?.child(4)?.child(index as i32)?));
        taps.push_back(Self::CONFIRM);
        Some(())
    }

    pub fn review(_count: usize, taps: &mut VecDeque<Self>) {
        taps.push_back(Self::CONFIRM);
    }

    pub fn letter(letter: u8, _alphabet: &[u8], taps: &mut VecDeque<Self>) -> Option<()> {
        taps.push_back(Self::Key(letter));
        Some(())
    }

    pub fn switch_keyboard() -> Option<Self> {
        Some(Self::center(screen()?.child(3)?.child(0)?))
    }

    pub fn pin(value: &str, taps: &mut VecDeque<Self>) -> Option<()> {
        let keypad = screen()?.child(2)?;
        for digit in value.bytes() {
            let index = match digit {
                b'1'..=b'9' => (digit - b'1') as i32,
                b'0' => 10,
                _ => return None,
            };
            taps.push_back(Self::center(keypad.child(index)?));
        }
        Some(())
    }

    pub fn passphrase(value: &str, taps: &mut VecDeque<Self>) -> Option<()> {
        let keys = screen()?.child(2)?;
        let mut caps = false;
        let mut symbols = false;
        for letter in value.bytes() {
            if letter == b' ' {
                taps.push_back(Self::center(keys.child(CHILD_INDEX_SPACE)?));
                continue;
            }
            if !letter.is_ascii_digit() {
                let symbol = crate::keyboard::ALPHABETS[3].contains(&letter);
                if !symbol && !letter.is_ascii_alphabetic() {
                    return None;
                }
                if symbol != symbols {
                    taps.push_back(Self::center(keys.child(CHILD_INDEX_SYMBOLS)?));
                    symbols = symbol;
                    caps = false;
                }
                if letter.is_ascii_uppercase() != caps {
                    taps.push_back(Self::center(keys.child(CHILD_INDEX_CAPSLOCK)?));
                    caps = !caps;
                }
            }
            taps.push_back(Self::Key(letter));
        }
        Some(())
    }

    // Resolve each key after the preceding mode switch has changed the layout.
    fn key(letter: u8) -> Option<Self> {
        let keys = screen()?.child(2)?;
        if keys.has_class::<class::KeyboardTag>() {
            let keyboard = keys.try_downcast::<class::KeyboardTag>().ok()?;
            return Self::matrix_key(&keyboard, letter);
        }
        // The word and passphrase keyboards use a separate button matrix for each row.
        for i in 0..4 {
            let row = keys
                .child(i)?
                .try_downcast::<class::ButtonmatrixTag>()
                .ok()?;
            if let Some(tap) = Self::matrix_key(&row, letter) {
                return Some(tap);
            }
        }
        None
    }

    fn matrix_key(matrix: &impl ButtonmatrixExt, letter: u8) -> Option<Self> {
        let map = matrix.get_map();
        let rows: Vec<_> = map.split(|s| s.to_bytes() == b"\n").collect();
        let (left, top, right, bottom) = matrix.get_coords();
        for (i, row) in rows.iter().enumerate() {
            if let Some(col) = row.iter().position(|key| key.to_bytes() == [letter]) {
                // The number keyboard has a double-width last button on its first three rows.
                let columns = if rows.len() == 4 && row.len() == 4 {
                    5
                } else {
                    row.len()
                };
                return Some(Self::Tap {
                    x: left + (right - left) * (2 * col + 1) as i32 / (2 * columns) as i32,
                    y: top + (bottom - top) * (2 * i + 1) as i32 / (2 * rows.len()) as i32,
                });
            }
        }
        None
    }
}

pub struct TouchInput {
    socket: InputSocket,
    active: Option<(i32, i32)>,
}

impl TouchInput {
    pub fn bind(port: u16) -> io::Result<Self> {
        Ok(Self {
            socket: InputSocket::bind(port)?,
            active: None,
        })
    }

    pub fn idle_fd(&self) -> Option<std::os::fd::RawFd> {
        self.socket.idle_fd()
    }

    pub fn poll(&mut self, mut push: impl FnMut(TouchScreenEvent)) -> io::Result<()> {
        let gesture = if self.active.is_some() {
            self.socket.poll::<Gesture>()?
        } else {
            crate::actions::next_gesture(&mut self.socket)?
        };
        let Some(gesture) = gesture else {
            if !self.socket.connected()
                && let Some((x, y)) = self.active.take()
            {
                push(TouchScreenEvent {
                    x,
                    y,
                    pressed: false,
                });
            }
            return Ok(());
        };
        if self.active.is_some() && !matches!(gesture, Gesture::Touch { .. }) {
            tracing::warn!("Cannot tap or slide during an active touch");
            return Ok(());
        };
        // LVGL computes hit areas when drawing. Even a raw tap can arrive
        // before the first refresh of a newly loaded screen.
        if self.active.is_none()
            && let Some(display) = LvDisplay::get_default()
        {
            display.refresh_now().unwrap();
        }
        let (x, y) = match gesture {
            Gesture::Key(letter) => {
                let Some(Gesture::Tap { x, y }) = Gesture::key(letter) else {
                    tracing::warn!("Key unavailable on current keyboard");
                    crate::actions::cancel_pending();
                    return Ok(());
                };
                (x, y)
            }
            Gesture::SlideToConfirm => {
                for x in (60..=420).step_by(60) {
                    push(TouchScreenEvent {
                        x,
                        y: 725,
                        pressed: true,
                    });
                }
                push(TouchScreenEvent {
                    x: 420,
                    y: 725,
                    pressed: false,
                });
                return Ok(());
            }
            Gesture::Tap { x, y } | Gesture::Touch { x, y, .. } => (x, y),
        };
        if !(0..SCREEN_WIDTH as i32).contains(&x) || !(0..SCREEN_HEIGHT as i32).contains(&y) {
            tracing::warn!("Touch outside screen: ({x}, {y})");
            return Ok(());
        }
        if let Gesture::Touch { pressed, .. } = gesture {
            self.active = pressed.then_some((x, y));
            push(TouchScreenEvent { x, y, pressed });
        } else {
            push(TouchScreenEvent {
                x,
                y,
                pressed: true,
            });
            push(TouchScreenEvent {
                x,
                y,
                pressed: false,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;

    fn poll(input: &mut TouchInput) -> Vec<(i32, i32, bool)> {
        let mut events = Vec::new();
        input.poll(|e| events.push((e.x, e.y, e.pressed))).unwrap();
        events
    }

    #[test]
    fn test_poll_tap() {
        let mut input = TouchInput::bind(0).unwrap();
        let mut client = TcpStream::connect(input.socket.addr()).unwrap();
        client
            .write_all(
                br#"{"event":"tap","slider":"top","position":10}
{"event":"tap","x":-1,"y":0}
{"event":"tap","x":480,"y":0}
{"event":"touch","x":0,"y":800,"pressed":true}
{"event":"tap","x":479,"y":799}
"#,
            )
            .unwrap();
        for _ in 0..4 {
            assert!(poll(&mut input).is_empty());
        }
        assert_eq!(poll(&mut input), [(479, 799, true), (479, 799, false)]);
    }

    #[test]
    fn test_poll_drag_and_disconnect() {
        let mut input = TouchInput::bind(0).unwrap();
        let addr = input.socket.addr();
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(
                br#"{"event":"touch","x":0,"y":0,"pressed":true}
{"event":"touch","x":200,"y":50,"pressed":true}
{"event":"touch","x":200,"y":50,"pressed":false}
{"event":"touch","x":100,"y":30,"pressed":true}
"#,
            )
            .unwrap();
        assert_eq!(poll(&mut input), [(0, 0, true)]);
        assert_eq!(poll(&mut input), [(200, 50, true)]);
        assert_eq!(poll(&mut input), [(200, 50, false)]);
        assert_eq!(poll(&mut input), [(100, 30, true)]);
        assert!(poll(&mut input).is_empty());
        drop(client);
        assert_eq!(poll(&mut input), [(100, 30, false)]);
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(b"{\"event\":\"tap\",\"x\":10,\"y\":20}\n")
            .unwrap();
        assert_eq!(poll(&mut input), [(10, 20, true), (10, 20, false)]);
    }
}
