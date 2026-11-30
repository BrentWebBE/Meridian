//! Reading PipeWire's `wpctl` output, shared by the compositor (volume keys)
//! and the bar (volume icon).

/// Parse `wpctl get-volume` output such as `Volume: 0.45` or
/// `Volume: 0.45 [MUTED]`: the level and whether it is muted.
pub fn parse_volume(output: &str) -> Option<(f64, bool)> {
    let mut words = output.split_whitespace();
    if words.next()? != "Volume:" {
        return None;
    }
    let level: f64 = words.next()?.parse().ok()?;
    Some((level, output.contains("[MUTED]")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_output_is_parsed() {
        assert_eq!(parse_volume("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(parse_volume("Volume: 0.30 [MUTED]\n"), Some((0.30, true)));
        assert_eq!(parse_volume("nonsense"), None);
    }
}
