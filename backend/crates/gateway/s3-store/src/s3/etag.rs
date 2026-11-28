use coffret_usecase::ProviderHash;

/// Reads an ETag S3 answered with as the digest the port speaks.
///
/// S3 quotes its ETags; the quotes are transport syntax, not part of the
/// digest, and leaving them in would make the value fail to compare against
/// anything computed locally. One reading for every place an ETag arrives — a
/// listing, the answer to a write and the answer to a `HeadObject` — so they
/// cannot spell one digest two ways.
pub(crate) fn provider_hash(tag: &str) -> ProviderHash {
    ProviderHash::new(tag.trim_matches('"'))
}
