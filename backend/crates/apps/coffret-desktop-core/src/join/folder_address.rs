/// The one place Drive shows a folder at.
const DRIVE: &str = "https://drive.google.com/drive/";

/// The Drive folder `typed` names: the folder's address as the browser shows
/// it, or the folder's ID by itself. `None` for anything else.
///
/// The address is `https://drive.google.com/drive/folders/<id>`, with `u/<n>/`
/// before `folders` where the browser is signed in to several accounts, and
/// with whatever query or fragment follows it. Nothing looser is read: what is
/// refused here is refused before a secret is spent, and a guess at an ID would
/// cost the person a consent to find out about.
pub(crate) fn folder_id(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let id = match typed.strip_prefix(DRIVE) {
        Some(path) => {
            let path = path.split(['?', '#']).next().unwrap_or_default();
            let path = after_account(path).unwrap_or(path);
            let id = path.strip_prefix("folders/")?;
            id.strip_suffix('/').unwrap_or(id)
        }
        None => typed,
    };
    let spelled = |character: char| character.is_ascii_alphanumeric() || "-_".contains(character);
    (!id.is_empty() && id.chars().all(spelled)).then(|| id.to_owned())
}

/// What follows `u/<n>/` in `path`, where it starts with that.
fn after_account(path: &str) -> Option<&str> {
    let (account, rest) = path.strip_prefix("u/")?.split_once('/')?;
    (!account.is_empty() && account.chars().all(|digit| digit.is_ascii_digit())).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "1AbC-dEf_GhIjKlMnOpQrStUvWxYz01234";

    // LA-50: every form the browser shows, and the ID by itself, name one
    // folder.
    #[test]
    fn every_address_of_a_folder_and_its_id_name_the_same_folder() {
        for typed in [
            ID.to_owned(),
            format!("  {ID}\n"),
            format!("https://drive.google.com/drive/folders/{ID}"),
            format!("https://drive.google.com/drive/folders/{ID}/"),
            format!("https://drive.google.com/drive/folders/{ID}?usp=sharing"),
            format!("https://drive.google.com/drive/folders/{ID}?resourcekey=a/b&hl=en#here"),
            format!("https://drive.google.com/drive/u/0/folders/{ID}"),
            format!("https://drive.google.com/drive/u/12/folders/{ID}?usp=drive_link"),
        ] {
            assert_eq!(folder_id(&typed).as_deref(), Some(ID), "{typed}");
        }
    }

    #[test]
    fn anything_else_names_none() {
        for typed in [
            "",
            "   ",
            "https://drive.google.com/drive/folders/",
            "https://drive.google.com/drive/my-drive",
            "https://drive.google.com/drive/u/0/my-drive",
            "https://drive.google.com/drive/u//folders/abc",
            "https://drive.google.com/drive/u/me/folders/abc",
            "https://drive.google.com/drive/folders/abc/def",
            "https://drive.google.com/drive/folders/a%20b",
            "https://drive.google.com/file/d/abc/view",
            "https://drive.google.com/open?id=abc",
            "http://drive.google.com/drive/folders/abc",
            "https://drive.google.com.example/drive/folders/abc",
            "https://example.com/drive/folders/abc",
            "drive.google.com/drive/folders/abc",
            "two words",
            "a'b",
        ] {
            assert_eq!(folder_id(typed), None, "{typed:?}");
        }
    }
}
