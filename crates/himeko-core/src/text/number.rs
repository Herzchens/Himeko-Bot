//! Long numbers, such as phone numbers and IDs, digit by digit.

/// Digits from which on nobody follows millions and hundreds of thousands.
const LONG: usize = 7;
/// Digits of the largest amount that is still said as one.
const AMOUNT: usize = 12;

/// Puts spaces between the digits of long numbers. Round amounts such as
/// `1000000`, and numbers written in groups, are said as they are.
pub fn spell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for run in text
        .as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
    {
        let amount = run.len() <= AMOUNT && run[0] != b'0' && run.ends_with(b"000");
        if run.len() < LONG || !run[0].is_ascii_digit() || amount {
            out.push_str(&String::from_utf8_lossy(run));
            continue;
        }
        for (at, digit) in run.iter().enumerate() {
            if at > 0 {
                out.push(' ');
            }
            out.push(char::from(*digit));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_are_read_digit_by_digit() {
        for (written, read) in [
            ("1234567890", "1 2 3 4 5 6 7 8 9 0"),
            ("gọi 0987654321 nhé", "gọi 0 9 8 7 6 5 4 3 2 1 nhé"),
            ("mã 1234567.", "mã 1 2 3 4 5 6 7."),
            ("0900000000", "0 9 0 0 0 0 0 0 0 0"),
            ("1000000000000", "1 0 0 0 0 0 0 0 0 0 0 0 0"),
        ] {
            assert_eq!(spell(written), read);
        }
    }

    #[test]
    fn amounts_stay_whole() {
        for text in [
            "123456",
            "năm 2026",
            "1000000 đồng",
            "12500000",
            "1.234.567.890",
            "20:30, 3.1415",
        ] {
            assert_eq!(spell(text), text);
        }
    }
}
