/// A checkpoint's generation, read off its name.
pub fn checkpoint_generation(name: &str) -> Option<u64> {
    name.strip_prefix("idx-")?
        .strip_suffix(".cfrt")?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_checkpoint_off_its_name() {
        assert_eq!(checkpoint_generation("idx-40.cfrt"), Some(40));
        assert_eq!(checkpoint_generation("head-40.cfrt"), None);
    }
}
