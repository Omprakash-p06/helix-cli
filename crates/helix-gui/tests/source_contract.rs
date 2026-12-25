use std::path::Path;
#[test]
fn enforce_presentation_contract() -> std::io::Result<()> {
    fn visit(dir: &Path) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                visit(&path)?;
                continue;
            }
            if !path.extension().is_some_and(|ext| ext == "rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path)?;
            assert!(
                src.lines().count() < 350,
                "{} has {} lines",
                path.display(),
                src.lines().count()
            );
            for pattern in [
                ".unwrap(",
                ".expect(",
                "todo!(",
                "unimplemented!(",
                "\"demo\"",
            ] {
                assert!(
                    !src.contains(pattern),
                    "{} contains {pattern}",
                    path.display()
                );
            }
            if !path.ends_with("theme.rs") {
                assert!(
                    !src.contains("0x")
                        && !src
                            .as_bytes()
                            .windows(7)
                            .any(|w| w[0] == b'#' && w[1..].iter().all(u8::is_ascii_hexdigit)),
                    "inline color in {}",
                    path.display()
                );
            }
        }
        Ok(())
    }
    visit(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

#[test]
fn app_field_budget() {
    let app = include_str!("../src/lib.rs")
        .split_once("pub struct App {")
        .and_then(|(_, s)| s.split_once('}'))
        .map(|(body, _)| body)
        .unwrap_or_default();
    let fields = app.lines().filter(|l| l.contains(':')).count();
    assert!((1..=20).contains(&fields), "Root has {fields} fields");
}
