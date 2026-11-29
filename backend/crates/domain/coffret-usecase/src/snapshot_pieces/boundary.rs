use coffret_model::EntryPath;

/// Whether `path` is a piece boundary: whether the plain BLAKE3-256 hash of
/// its canonical bytes (spec: EP-3), read as a little-endian integer from its
/// first eight bytes, is a multiple of `divisor` (spec: FM-16).
///
/// A property of the one path alone, so that adding or removing an Entry
/// moves no boundary but its own.
///
/// Plain rather than keyed. A keyed hash would need a purpose key of its own,
/// since no key is used for two purposes (spec: KD-4), and that is a change of
/// the purpose registry for what is only a writer's parameter; and what it
/// would hide is little: the paths never reach Storage outside encrypted
/// payloads, so all a boundary shows Storage is the size of the encrypted
/// pieces either side of it. Plain, the cut needs no key material, is the same
/// in every Master Key epoch, and is the same on every device, so two devices
/// at one catalog cut it into the same ranges.
///
/// A `divisor` of 0 or 1 makes every path a boundary.
pub fn is_boundary(path: &EntryPath, divisor: u64) -> bool {
    if divisor <= 1 {
        return true;
    }
    let hash = blake3::hash(path.as_str().as_bytes());
    let mut head = [0; 8];
    head.copy_from_slice(&hash.as_bytes()[..8]);
    u64::from_le_bytes(head) % divisor == 0
}
