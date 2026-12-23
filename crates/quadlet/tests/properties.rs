//! What has to hold for any file, not just the ones someone thought of.

use proptest::prelude::*;
use quadlet::QuadletFile;

/// Lines that make a readable file in any order, with the odd cases common.
fn readable_file() -> impl Strategy<Value = String> {
    let line = prop::sample::select(vec![
        "[Container]",
        "[Service]",
        " [Install] ",
        "Image=x",
        "  Image = y  ",
        "Volume=/a:/a",
        "Volume=",
        "Volume=/a:/a \\",
        "\tExec=run \\",
        "Exec=a\\",
        "WantedBy=default.target",
        "WantedBy=other.target default.target",
        "# comment",
        "; Volume=/old \\",
        "",
        "   ",
    ]);
    let eol = prop::sample::select(vec!["\n", "\n", "\n", "\r\n"]);
    prop::collection::vec((line, eol), 0..14).prop_map(|lines| {
        let body: String = lines.iter().map(|(l, e)| format!("{l}{e}")).collect();
        // The last line closes any `\` still open.
        format!("[Container]\n{body}[End]\nLast=1\n")
    })
}

#[derive(Debug, Clone)]
enum Edit {
    Set(&'static str, &'static str, String),
    Add(&'static str, &'static str, String),
    Remove(&'static str, &'static str),
    Boot(bool),
}

fn edit() -> impl Strategy<Value = Edit> {
    let place = prop::sample::select(vec![
        ("Container", "Image"),
        ("Container", "Volume"),
        ("Service", "Exec"),
        ("Install", "WantedBy"),
        ("New", "Key"),
    ]);
    let value = "[a-z/:=.# ]{0,8}";
    prop_oneof![
        (place.clone(), value).prop_map(|((s, k), v)| Edit::Set(s, k, v)),
        (place.clone(), value).prop_map(|((s, k), v)| Edit::Add(s, k, v)),
        place.prop_map(|(s, k)| Edit::Remove(s, k)),
        any::<bool>().prop_map(Edit::Boot),
    ]
}

/// How many lines differ between the part both texts start with and the part
/// both end with, in each text.
fn changed(before: &str, after: &str) -> (usize, usize) {
    let (a, b): (Vec<_>, Vec<_>) = (
        before.split_inclusive('\n').collect(),
        after.split_inclusive('\n').collect(),
    );
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    let same = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    (a.len() - same, b.len() - same)
}

/// Every entry except those of one key.
fn others(file: &QuadletFile, section: &str, key: &str) -> Vec<(String, String, String)> {
    file.entries()
        .filter(|e| (e.section, e.key) != (section, key))
        .map(|e| (e.section.into(), e.key.into(), e.value.into()))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn any_text_comes_back_exactly(text in any::<String>()) {
        prop_assert_eq!(QuadletFile::parse(&text).to_string(), text);
    }

    #[test]
    fn text_full_of_special_characters_comes_back_exactly(text in r"[\[\]=#;\\ \t\r\na-c]{0,40}") {
        prop_assert_eq!(QuadletFile::parse(&text).to_string(), text);
    }

    #[test]
    fn set_changes_one_line(text in readable_file(), value in "[0-9]{1,6}") {
        let mut file = QuadletFile::parse(&text);
        prop_assert_eq!(file.problems(), []);
        let had = file.entries().any(|e| (e.section, e.key) == ("Container", "Image"));
        let rest = others(&file, "Container", "Image");
        file.set("Container", "Image", &value).unwrap();

        prop_assert_eq!(file.get("Container", "Image"), Some(value.as_str()));
        prop_assert_eq!(others(&file, "Container", "Image"), rest);
        let expected = if had { (1, 1) } else { (0, 1) };
        let (gone, new) = changed(&text, &file.to_string());
        prop_assert!(new == expected.1 && gone == expected.0, "{gone} lines became {new}");
    }

    #[test]
    fn add_only_inserts_a_line(text in readable_file()) {
        let mut file = QuadletFile::parse(&text);
        let mut values: Vec<String> =
            file.get_all("Container", "Volume").iter().map(|v| v.to_string()).collect();
        values.push("/new:/new".into());
        let rest = others(&file, "Container", "Volume");
        file.add("Container", "Volume", "/new:/new").unwrap();

        prop_assert_eq!(file.get_all("Container", "Volume"), values);
        prop_assert_eq!(others(&file, "Container", "Volume"), rest);
        prop_assert_eq!(changed(&text, &file.to_string()), (0, 1));
    }

    /// The in-memory file and its text never disagree, whatever was done to
    /// it, and a refused edit leaves both alone.
    #[test]
    fn edits_read_back_the_same(
        text in prop_oneof![readable_file(), r"\[Container\]\n[\[\]=#;\\ \r\na-c]{0,30}"],
        edits in prop::collection::vec(edit(), 1..6),
    ) {
        let mut file = QuadletFile::parse(&text);
        for edit in edits {
            let before = file.to_string();
            let done = match &edit {
                Edit::Set(s, k, v) => file.set(s, k, v),
                Edit::Add(s, k, v) => file.add(s, k, v),
                Edit::Remove(s, k) => file.remove(s, k),
                Edit::Boot(on) => file.set_starts_at_boot(*on),
            };
            if done.is_err() {
                prop_assert_eq!(file.to_string(), before, "{:?}", edit);
            } else if let Edit::Boot(on) = edit {
                prop_assert_eq!(file.starts_at_boot(), on);
            }
            prop_assert_eq!(&QuadletFile::parse(&file.to_string()), &file, "{:?}", edit);
        }
    }
}
