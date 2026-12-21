// SPDX-License-Identifier: Apache-2.0

use super::{CanCancel, ConfirmParams, EnterStringParams, MAX_CONFIRM_BODY_SIZE};
use core::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

#[macro_export]
macro_rules! log_screen {
    ($event:ident($($arg:expr),* $(,)?)) => {
        let _screen = $crate::ui::log::$event($($arg),*);
    };
}

#[cfg(feature = "simulator")]
pub mod simulator;

#[cfg(feature = "simulator")]
use simulator::{Guard, Screen, show};

#[cfg(not(feature = "simulator"))]
pub struct Guard;

macro_rules! screen {
    ($name:expr $(, $field:ident)* $(; $event:expr)?) => {{
        #[cfg(feature = "simulator")]
        {
            // Some diagnostic fields are only used by RTT.
            let _ = ($name, $($field,)*);
            $(show($event))?
        }
        #[cfg(not(feature = "simulator"))]
        {
            rtt_target::rprintln!(
                concat!("INFO screen={}" $(, " ", stringify!($field), "={}")*),
                $name $(, $field)*
            );
            Guard
        }
    }};
}

pub fn confirm(params: &ConfirmParams<'_>) -> Guard {
    let truncated;
    let body = if params.body.len() > MAX_CONFIRM_BODY_SIZE {
        let end = params.body.floor_char_boundary(MAX_CONFIRM_BODY_SIZE);
        truncated = alloc::format!("{}...", &params.body[..end]);
        truncated.as_str()
    } else {
        params.body
    };
    let ConfirmParams {
        title,
        longtouch,
        scrollable,
        accept_only,
        accept_is_nextarrow,
        display_size,
        ..
    } = *params;
    screen!(
        "confirm", title, body, longtouch, scrollable, accept_only, accept_is_nextarrow, display_size;
        Screen::Confirm { title, body, longtouch, accept_only }
    )
}

pub fn status(body: &str, success: bool) {
    screen!("status", body, success; Screen::Status { body, success });
}

pub fn waiting(message: &str) {
    screen!("waiting", message);
}

pub fn enter_string(params: &EnterStringParams<'_>, can_cancel: CanCancel, _preset: &str) -> Guard {
    let title = params.title;
    let hidden = params.hide;
    let wordlist = params.wordlist.is_some();
    let longtouch = params.longtouch;
    let can_cancel = matches!(can_cancel, CanCancel::Yes);
    let pin = params.pin;
    let passphrase = params.passphrase;
    screen!(
        "enter_string", title, hidden, wordlist, longtouch, can_cancel, pin, passphrase;
        Screen::EnterString { params, can_cancel, preset_len: _preset.len() }
    )
}

pub fn menu(title: Option<&str>, words: &[&str]) -> Guard {
    let count = words.len();
    let title = title.unwrap_or_default();
    let guard = screen!("menu", title, count; Screen::Menu { title, items: words });
    #[cfg(not(feature = "simulator"))]
    for (index, text) in words.iter().enumerate() {
        screen!("menu_item", index, text);
    }
    guard
}

pub fn choice(
    message: &str,
    left: Option<&str>,
    middle: Option<&str>,
    right: Option<&str>,
) -> Guard {
    // BitBox02 firmware disables Debug formatting, so RTT needs Display values.
    let [left, middle, right] = [left, middle, right].map(Option::unwrap_or_default);
    screen!("trinary_choice", message, left, middle, right; Screen::TrinaryChoice { message, left, middle, right })
}

pub fn show_mnemonic(words: &[&str]) -> Guard {
    let count = words.len();
    let words = Zeroizing::new(words.join(" "));
    let words = words.as_str();
    screen!("show_mnemonic", count, words; Screen::ShowMnemonic { words })
}

pub fn quiz_mnemonic_word(word_idx: usize, num_words: usize, choices: &[&str]) -> Guard {
    let choices = Zeroizing::new(choices.join(" "));
    let choices = choices.as_str();
    screen!(
        "quiz_mnemonic_word", word_idx, num_words, choices;
        Screen::QuizMnemonicWord { choices }
    )
}

pub fn recipient(recipient: &str, amount: &str) -> Guard {
    screen!("recipient", recipient, amount; Screen::Recipient { recipient, amount })
}

pub fn swap(title: &str, from: &str, to: &str) -> Guard {
    screen!("swap", title, from, to; Screen::Swap { title, from, to })
}

pub fn total_fee(total: &str, fee: &str, longtouch: bool) -> Guard {
    screen!("total_fee", total, fee, longtouch; Screen::TotalFee { total, fee, longtouch })
}

pub fn progress(title: &str) {
    screen!("progress", title);
}

pub fn progress_update(numerator: u32, denominator: u32) {
    screen!("progress_update", numerator, denominator);
}

pub fn print_screen(message: &str) {
    screen!("print_screen", message);
}

pub fn simple(screen: &'static str) {
    screen!(screen);
}

pub fn orientation() -> Guard {
    screen!("orientation"; Screen::Orientation)
}

pub fn orientation_ready() {
    screen!("orientation_ready"; Screen::OrientationReady);
}

pub fn welcome() {
    screen!("welcome"; Screen::Welcome);
}

pub fn lockscreen(visible: bool) {
    static SHOWING: AtomicBool = AtomicBool::new(false);
    if SHOWING.swap(visible, Ordering::Relaxed) != visible {
        if visible {
            screen!("lockscreen"; Screen::Lockscreen);
        } else {
            simple("logo");
        }
    }
}
