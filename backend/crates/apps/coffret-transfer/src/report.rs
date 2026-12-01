//! How the report shows what it counted.

use crate::listing::{by_role, Object, Tally};

/// What was written, a line per role.
pub fn print_written(written: &[&Object]) {
    for (role, tally) in by_role(written.iter().copied()) {
        println!("   {:<44}{}", role.described(), shown(tally));
    }
    println!(
        "   {:<44}{}",
        "written in all",
        shown(Tally::of(written.iter().copied()))
    );
}

/// A tally as the report shows it: the objects, the bytes, and the bytes in
/// MiB.
pub fn shown(tally: Tally) -> String {
    format!(
        "{:>7} objects {:>15} bytes ({:.2} MiB)",
        tally.objects,
        tally.bytes,
        tally.bytes as f64 / (1024.0 * 1024.0)
    )
}

/// `count` of `thing`, the noun in the plural unless there is one.
pub fn counted(count: usize, thing: &str) -> String {
    match count {
        1 => format!("1 {thing}"),
        _ => format!("{count} {thing}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_in_the_plural_unless_there_is_one() {
        assert_eq!(counted(0, "piece"), "0 pieces");
        assert_eq!(counted(1, "piece"), "1 piece");
        assert_eq!(counted(12, "segment"), "12 segments");
    }
}
