/// One Entry of the catalog, every column a Snapshot carries for it.
pub type CatalogRow = (
    String,         // path
    String,         // captured_path
    Vec<u8>,        // container_id
    i64,            // entry_number
    i64,            // offset
    i64,            // size
    i64,            // mtime
    Option<i64>,    // btime
    i64,            // deposited_at
    Vec<u8>,        // hash
    Option<String>, // mime
);
