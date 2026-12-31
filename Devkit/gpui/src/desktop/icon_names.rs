use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
};

const FILE_LIMIT: u64 = 16 << 20;
const TYPE_LIMIT: usize = 128;

#[derive(Default)]
pub(super) struct IconNames {
    aliases: HashMap<String, String>,
    icons: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
    generic: HashMap<String, String>,
}

fn is_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && name.len() <= 255 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".+-_".contains(&byte))
}

fn is_type(kind: &str) -> bool {
    kind.len() <= 255 && kind.split_once('/').is_some_and(|(media, name)| is_name(media) && is_name(name))
}

fn contents(path: &str, limit: u64) -> Option<String> {
    let file = std::fs::metadata(path).ok().filter(|details| details.is_file() && details.len() <= limit).and_then(|_| File::open(path).ok())?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

fn rows(path: &str, is_icon: bool, mut add: impl FnMut(String, String)) {
    let text = contents(path, FILE_LIMIT).unwrap_or_default();
    for line in text.split(['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}']) {
        let row = line.split('#').next().unwrap_or_default();
        let (kind, value) = if is_icon {
            let Some((kind, icon)) = row.split_once(':') else { continue };
            (kind.trim(), icon.trim())
        } else {
            let mut fields = row.split_whitespace();
            let (Some(kind), Some(other), None) = (fields.next(), fields.next(), fields.next()) else { continue };
            (kind, other)
        };
        let kind = kind.to_lowercase();
        if !is_type(&kind) {
            continue;
        }
        if is_icon && is_name(value) {
            add(kind, value.to_owned());
        } else if !is_icon && is_type(value) {
            add(kind, value.to_ascii_lowercase());
        }
    }
}

impl IconNames {
    pub(super) fn new<'a>(folders: impl IntoIterator<Item = &'a str>) -> Self {
        let mut names = Self::default();
        for folder in folders.into_iter().filter(|folder| !folder.split('/').any(|part| part == "..")) {
            let path = |file: &str| format!("{folder}/mime/{file}");
            rows(&path("aliases"), false, |kind, other| { names.aliases.entry(kind).or_insert(other); });
            rows(&path("icons"), true, |kind, icon| { names.icons.entry(kind).or_insert(icon); });
            rows(&path("subclasses"), false, |kind, parent| names.parents.entry(kind).or_default().push(parent));
            rows(&path("generic-icons"), true, |kind, icon| { names.generic.entry(kind).or_insert(icon); });
        }
        names
    }

    fn canonical<'a>(&'a self, kind: &'a str) -> &'a str {
        let mut current = kind;
        let mut seen = HashSet::new();
        while let Some(next) = self.aliases.get(current) {
            if !seen.insert(current) {
                return kind;
            }
            current = next;
        }
        current
    }

    pub(super) fn of(&self, kind: &str) -> Vec<String> {
        let kind = kind.to_lowercase();
        if !is_type(&kind) {
            return vec!["unknown".into()];
        }
        let first = self.canonical(&kind);
        let media = format!("{}-x-generic", first.split('/').next().unwrap_or_default());
        let mut kinds = vec![first];
        let mut names = Vec::new();
        let mut append = |name: String| if !names.contains(&name) { names.push(name) };
        let mut index = 0;
        while let Some(&current) = kinds.get(index) {
            index += 1;
            if let Some(icon) = self.icons.get(current) {
                append(icon.clone());
            }
            append(current.replace('/', "-"));
            if let Some(generic) = self.generic.get(current) {
                append(generic.clone());
            } else if index == 1 && media != "application-x-generic" {
                append(media.clone());
            }
            for parent in self.parents.get(current).into_iter().flatten() {
                let next = self.canonical(parent);
                if kinds.len() < TYPE_LIMIT && !kinds.contains(&next) {
                    kinds.push(next);
                }
            }
        }
        append(media);
        append("unknown".into());
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test_folder::TestFolder;

    fn names_of(root: &TestFolder, folders: &[&str]) -> IconNames {
        let folders: Vec<String> = folders.iter().map(|folder| root.path(folder)).collect();
        IconNames::new(folders.iter().map(String::as_str))
    }

    #[test]
    fn icon_names_follow_aliases_and_parents_through_the_data_folders_in_order() {
        let root = TestFolder::new();
        root.write("own/mime/aliases", "# aliases\r\nimage/old text/middle\r\ntext/middle text/new # chain\r\ntext/a text/b\ntext/b text/a");
        root.write("system/mime/aliases", "image/old image/wrong\ntext/base text/plain");
        root.write("own/mime/icons", "text/new:custom\r\ntext/plain:..\r\ntext/a:../bad");
        root.write("system/mime/icons", "text/new:wrong\ntext/plain:document\napplication/root:base");
        root.write("own/mime/subclasses", "text/new text/base\r\ntext/plain application/root\napplication/root image/old");
        root.write("system/mime/subclasses", "text/new text/plain\ntext/new application/other\ntext/new ../bad");
        root.write("own/mime/generic-icons", "text/new:generic # first\r\ntext/plain:generic\ntext/a:bad/path");
        root.write("system/mime/generic-icons", "text/new:wrong\napplication/root:root-generic");
        let names = names_of(&root, &["own", "missing", "system"]);
        assert_eq!(
            names.of("Image/Old"),
            ["custom", "text-new", "generic", "document", "text-plain", "application-other", "base", "application-root", "root-generic", "text-x-generic", "unknown"]
        );
        assert_eq!(names.of("text/a"), ["text-a", "text-x-generic", "unknown"]);
    }

    #[test]
    fn a_type_without_its_own_icon_has_the_generic_one_of_the_first_folder() {
        let root = TestFolder::new();
        root.write("own/mime/generic-icons", "application/pdf:x-office-drawing\n");
        root.write("system/mime/generic-icons", "application/pdf:x-office-document\nApplication/Zip:package-x-generic\napplication/x-bad:../icon\nbroken\n");
        let names = names_of(&root, &["own", "system"]);
        assert_eq!(names.of("application/zip"), ["application-zip", "package-x-generic", "application-x-generic", "unknown"]);
        assert_eq!(names.of("application/pdf"), ["application-pdf", "x-office-drawing", "application-x-generic", "unknown"]);
        assert_eq!(names.of("application/x-bad"), ["application-x-bad", "application-x-generic", "unknown"]);
        assert_eq!(names_of(&root, &["own/../system"]).of("application/zip"), ["application-zip", "application-x-generic", "unknown"]);
    }

    #[test]
    fn media_keeps_its_own_generic_icon_ahead_of_its_parents() {
        let root = TestFolder::new();
        root.write("mime/subclasses", "audio/ogg application/ogg\nimage/svg+xml application/xml\napplication/vnd.android.package-archive application/java-archive\n");
        root.write("mime/generic-icons", "application/ogg:video-x-generic\napplication/xml:text-html\napplication/java-archive:package-x-generic\n");
        let names = names_of(&root, &[""]);
        assert_eq!(names.of("audio/ogg")[..4], ["audio-ogg", "audio-x-generic", "application-ogg", "video-x-generic"]);
        assert_eq!(names.of("image/svg+xml")[..4], ["image-svg+xml", "image-x-generic", "application-xml", "text-html"]);
        assert_eq!(
            names.of("application/vnd.android.package-archive"),
            ["application-vnd.android.package-archive", "application-java-archive", "package-x-generic", "application-x-generic", "unknown"]
        );
    }

    #[test]
    fn a_malformed_type_names_no_file() {
        for kind in ["", "../bad/path", "text/", "/png", "image/../../x", "image/png\0", "image/é"] {
            assert_eq!(IconNames::default().of(kind), ["unknown"], "{kind:?}");
        }
    }

    #[test]
    fn a_long_chain_of_parents_ends() {
        let root = TestFolder::new();
        let parents: String = (0..130).map(|index| format!("test/{index} test/{}\n", index + 1)).collect();
        root.write("mime/subclasses", &parents);
        let names = names_of(&root, &[""]).of("test/0");
        assert!(names.contains(&"test-127".into()) && !names.contains(&"test-128".into()));
    }

    #[test]
    fn a_database_file_is_regular_and_bounded() {
        let root = TestFolder::new();
        root.write("file", "abc");
        std::os::unix::fs::symlink(root.path("file"), root.path("link")).unwrap();
        for name in ["file", "link"] {
            assert_eq!(contents(&root.path(name), 3).as_deref(), Some("abc"));
            assert_eq!(contents(&root.path(name), 2), None);
        }
        for path in [root.path(""), root.path("missing"), "/dev/zero".into()] {
            assert_eq!(contents(&path, 3), None, "{path}");
        }
    }
}
