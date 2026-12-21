// SPDX-License-Identifier: Apache-2.0

use crate::backend::Gesture;
use bitbox_hal::ui::EnterStringParams;
use std::collections::VecDeque;

pub const ALPHABETS: &[&[u8]] = &[
    b"abcdefghijklmnopqrstuvwxyz",
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    b"0123456789",
    b" !\"#$%&'()*+,-./:;<=>?^[\\]@_{|}",
];

pub enum Keyboard {
    Wordlist {
        words: Vec<&'static str>,
        preset_len: usize,
    },
    Number,
    Text {
        default_to_digits: bool,
        special_chars: bool,
    },
    #[cfg(feature = "product-bitbox03")]
    Pin,
    #[cfg(feature = "product-bitbox03")]
    Passphrase,
}

impl Keyboard {
    pub fn new(params: &EnterStringParams<'_>, preset_len: usize) -> Self {
        if let Some(indices) = params.wordlist {
            let list = bip39::Language::English.word_list();
            return Self::Wordlist {
                words: indices.iter().map(|&i| list[i as usize]).collect(),
                preset_len,
            };
        }
        #[cfg(feature = "product-bitbox03")]
        if params.pin {
            return Self::Pin;
        } else if params.passphrase && !params.number_input {
            return Self::Passphrase;
        }
        if params.number_input {
            return Self::Number;
        }
        Self::Text {
            default_to_digits: params.default_to_digits,
            special_chars: params.special_chars,
        }
    }

    pub fn input(&self, value: &str, taps: &mut VecDeque<Gesture>) -> Option<()> {
        // INPUT_STRING_MAX_SIZE reserves one byte for the trailing NUL.
        if !value.is_ascii() || value.len() > 149 {
            return None;
        }
        let (modes, mut mode) = match *self {
            Self::Wordlist {
                ref words,
                preset_len,
            } => {
                return type_word(words, preset_len, value, taps);
            }
            #[cfg(feature = "product-bitbox03")]
            Self::Pin => return Gesture::pin(value, taps),
            #[cfg(feature = "product-bitbox03")]
            Self::Passphrase => return Gesture::passphrase(value, taps),
            Self::Number => (&ALPHABETS[2..3], 0),
            Self::Text {
                default_to_digits,
                special_chars,
            } => (
                &ALPHABETS[..if special_chars { 4 } else { 3 }],
                if default_to_digits { 2 } else { 0 },
            ),
        };
        for letter in value.bytes() {
            let target = modes.iter().position(|keys| keys.contains(&letter))?;
            while mode != target {
                taps.push_back(Gesture::switch_keyboard()?);
                mode = (mode + 1) % modes.len();
            }
            Gesture::letter(letter, modes[mode], taps)?;
        }
        Some(())
    }
}

fn type_word(
    words: &[&str],
    preset_len: usize,
    value: &str,
    taps: &mut VecDeque<Gesture>,
) -> Option<()> {
    if !words.contains(&value) {
        return None;
    }
    taps.extend(std::iter::repeat_n(Gesture::backspace(), preset_len));
    let mut candidates = words.to_vec();
    for (i, letter) in value.bytes().enumerate() {
        let mut alphabet: Vec<_> = candidates
            .iter()
            .filter_map(|s| s.as_bytes().get(i).copied())
            .collect();
        alphabet.dedup();
        Gesture::letter(letter, &alphabet, taps)?;
        candidates.retain(|s| s.as_bytes().get(i) == Some(&letter));
        // Both devices autocomplete as soon as the prefix is unique.
        if candidates.len() == 1 {
            break;
        }
    }
    Some(())
}
