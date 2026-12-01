/// A Keyring replica's generation and set digest, read off its name.
pub fn keyring_segment(name: &str) -> Option<(u64, &str)> {
    let rest = name.strip_prefix("key-")?.strip_suffix(".cfrt")?;
    let (generation, rest) = rest.split_once('-')?;
    let (digest, _replica) = rest.split_once("-r")?;
    Some((generation.parse().ok()?, digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_replica_off_its_name() {
        assert_eq!(
            keyring_segment("key-12-ab09-r2-of-3.cfrt"),
            Some((12, "ab09"))
        );
        assert_eq!(keyring_segment("key-x-ab09-r2-of-3.cfrt"), None);
        assert_eq!(keyring_segment("head-12.cfrt"), None);
    }
}
