//! The language of the interface: English until another is chosen. Each text is written in both where it is used.
use std::cell::Cell;

// Only the thread of the window shows texts. One per thread lets tests use both languages at once.
thread_local!(static SPANISH: Cell<bool> = const { Cell::new(false) });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    System,
    English,
    Spanish,
}

pub fn set(lang: Lang) {
    // LANG_SPANISH is 0x0A in the low ten bits.
    let system = || unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF == 0x0A;
    SPANISH.set(lang == Lang::Spanish || lang == Lang::System && system());
}

pub fn spanish() -> bool {
    SPANISH.get()
}

pub fn tr(en: &'static str, es: &'static str) -> &'static str {
    if spanish() { es } else { en }
}

/// "1 file", "2 files".
pub fn count(n: usize, one: (&str, &str), many: (&str, &str)) -> String {
    let (en, es) = if n == 1 { one } else { many };
    format!("{} {}", grouped(n), if spanish() { es } else { en })
}

/// 12345 as "12,345", or "12.345" in Spanish.
pub fn grouped(n: usize) -> String {
    let (digits, sign) = (n.to_string(), if spanish() { '.' } else { ',' });
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sign);
        }
        out.push(c);
    }
    out
}

/// Bytes in the units Windows uses: 1 KB is 1024 bytes.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut v, mut unit) = (bytes as f64, 0);
    // So that 1023.96 KB is not shown as 1024.0 KB.
    while v >= 1023.95 && unit < UNITS.len() - 1 {
        v /= 1024.;
        unit += 1;
    }
    let text = if unit == 0 || v >= 99.95 { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {}", if spanish() { text.replace('.', ",") } else { text }, UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_grouped() {
        assert_eq!([0, 999, 1000, 1234567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
        assert_eq!([0, 1023, 1024, 1536, 1048575, 5 << 30, 200 << 30].map(size), ["0 bytes", "1023 bytes", "1.0 KB", "1.5 KB", "1.0 MB", "5.0 GB", "200 GB"]);
        assert_eq!(count(1, ("file", "archivo"), ("files", "archivos")), "1 file");
    }
}
