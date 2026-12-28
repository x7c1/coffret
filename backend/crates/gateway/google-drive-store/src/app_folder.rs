/// A folder Drive listed as one a Library may live in.
///
/// The id is what every later call about the folder is addressed by, and the
/// name is what says which Library it holds (spec: FM-18). Whether the name is
/// one a Library's folder has is the layer above's to read, as it is of what
/// [`read_app_folder_name`](crate::read_app_folder_name) reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFolder {
    /// The id Drive minted for it.
    pub id: String,
    /// What Drive calls it.
    pub name: String,
}
