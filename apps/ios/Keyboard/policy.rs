const LIFETIME: f64 = 90.0;

#[no_mangle]
pub extern "C" fn remaining_seconds(wall_age: f64, uptime_age: f64) -> i32 {
    if !(0.0..LIFETIME).contains(&wall_age) || !(0.0..LIFETIME).contains(&uptime_age) {
        return 0;
    }
    (LIFETIME - wall_age.max(uptime_age)).ceil() as i32
}

fn allowed(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 4096
        && !text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

/// # Safety
/// Caller lends a contiguous UTF-8 buffer for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn candidate_allowed(data: *const u8, count: usize) -> bool {
    if data.is_null() || count > 4096 {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, count) };
    std::str::from_utf8(bytes).is_ok_and(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_closed_on_clock_changes_and_expiry() {
        assert_eq!(remaining_seconds(0., 0.), 90);
        assert_eq!(remaining_seconds(23., 89.1), 1);
        for age in [90., 101., -1., f64::NAN] {
            assert_eq!(remaining_seconds(age, 1.), 0);
            assert_eq!(remaining_seconds(1., age), 0);
        }
    }

    #[test]
    fn never_inject_return_or_direction_controls() {
        assert!(allowed("请 Lisa 确认 API。"));
        for text in [" ", "yes\n", "no\r", "\t", "a\u{202e}b", &"a".repeat(4097)] {
            assert!(!allowed(text));
        }
    }
}
