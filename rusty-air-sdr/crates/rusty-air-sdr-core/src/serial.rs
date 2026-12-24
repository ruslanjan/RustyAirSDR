// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The short form of a USB serial number.

/// The last four characters of a USB serial number, as a radio's name shows them. By characters, not bytes: a
/// dongle with a damaged EEPROM gives any text, and a cut inside a character would panic.
pub fn serial_tail(serial: &str) -> &str {
    let at = serial.char_indices().rev().nth(3).map_or(0, |(i, _)| i);
    &serial[at..]
}

#[cfg(test)]
mod tests {
    use super::serial_tail;

    #[test]
    fn a_serial_of_any_text_has_a_tail() {
        assert_eq!(serial_tail("00000001"), "0001");
        assert_eq!(serial_tail("ab"), "ab");
        assert_eq!(serial_tail(""), "");
        assert_eq!(serial_tail("\u{fffd}\u{fffd}x\u{fffd}\u{fffd}"), "\u{fffd}x\u{fffd}\u{fffd}");
    }
}
