// SPDX-License-Identifier: Apache-2.0

extern crate std;

use super::EnterStringParams;
use core::cell::Cell;
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "screen", rename_all = "snake_case")]
pub enum Screen<'a> {
    #[serde(skip)]
    Orientation,
    OrientationReady,
    Lockscreen,
    Welcome,
    Confirm {
        title: &'a str,
        body: &'a str,
        #[serde(skip)]
        longtouch: bool,
        #[serde(skip)]
        accept_only: bool,
    },
    Recipient {
        recipient: &'a str,
        amount: &'a str,
    },
    Swap {
        title: &'a str,
        from: &'a str,
        to: &'a str,
    },
    TotalFee {
        total: &'a str,
        fee: &'a str,
        #[serde(skip)]
        longtouch: bool,
    },
    Status {
        body: &'a str,
        success: bool,
    },
    EnterString {
        #[serde(skip)]
        params: &'a EnterStringParams<'a>,
        #[serde(skip)]
        can_cancel: bool,
        #[serde(skip)]
        preset_len: usize,
    },
    Menu {
        title: &'a str,
        items: &'a [&'a str],
    },
    TrinaryChoice {
        message: &'a str,
        left: &'a str,
        middle: &'a str,
        right: &'a str,
    },
    ShowMnemonic {
        words: &'a str,
    },
    QuizMnemonicWord {
        choices: &'a str,
    },
}

// Only borrow screen contents during dispatch. A prompt can return a cleanup
// callback that runs when its UI future completes or is dropped.
type Observer = fn(Screen<'_>) -> Option<fn()>;

std::thread_local! {
    static OBSERVER: Cell<Observer> = const { Cell::new(|_| None) };
}

pub fn set_observer(observer: Observer) {
    OBSERVER.set(observer);
}

pub struct Guard(Option<fn()>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(close) = self.0 {
            close();
        }
    }
}

pub(super) fn show(screen: Screen<'_>) -> Guard {
    Guard(OBSERVER.get()(screen))
}
