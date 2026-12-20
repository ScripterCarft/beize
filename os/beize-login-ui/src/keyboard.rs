//! The keyboard's layout as the bar names it: "DE". The one localed keeps,
//! which the compositor types with (its `keyboard`).

const FILE: &str = "/etc/vconsole.conf";

pub fn short() -> String {
    std::fs::read_to_string(FILE)
        .ok()
        .and_then(|text| name(&text))
        .unwrap_or_else(|| "US".into())
}

/// The first of XKBLAYOUT's layouts; none set is XKB's default.
fn name(text: &str) -> Option<String> {
    let value = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("XKBLAYOUT="))
        .next_back()?;
    let first = value.trim().trim_matches(['"', '\'']).split(',').next()?;
    (!first.is_empty()).then(|| first.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_first_layout() {
        assert_eq!(name("KEYMAP=de\nXKBLAYOUT=de\n").as_deref(), Some("DE"));
        assert_eq!(name("XKBLAYOUT=\"us,de\"").as_deref(), Some("US"));
        assert_eq!(name("KEYMAP=us"), None);
        assert_eq!(name("XKBLAYOUT="), None);
    }
}
