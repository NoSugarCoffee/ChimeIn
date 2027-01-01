use anyhow::{bail, ensure, Context, Result};
use semver::Version;
use std::{env, fs, io, path::Path, process::Command};
use toml_edit::{value, DocumentMut, Table};

const MANIFEST: &str = "apps/macos/Cargo.toml";
const LOCK: &str = "apps/macos/Cargo.lock";
const LOG: &str = "CHANGELOG.md";
const APP: &str = "com.chimein.macos";
const INLINE: &str = "com.chimein.inputmethod.Inline";

#[derive(Debug, PartialEq)]
struct Release {
    version: Version,
    build: i64,
}

fn version(text: &str) -> Result<Version> {
    let v = Version::parse(text)?;
    ensure!(v.build.is_empty(), "build metadata is not supported");
    if !v.pre.is_empty() {
        let (stage, n) = v.pre.split_once('.').context("expected beta.N or rc.N")?;
        ensure!(
            matches!(stage, "beta" | "rc") && n.parse::<u32>()? > 0,
            "expected beta.N or rc.N with positive N"
        );
    }
    Ok(v)
}

impl Release {
    fn read(doc: &DocumentMut) -> Result<Self> {
        let pkg = doc.get("package").context("missing package")?;
        ensure!(
            pkg.get("name").and_then(|item| item.as_str()) == Some("chimein-macos"),
            "wrong package"
        );
        let version = version(
            pkg.get("version")
                .and_then(|item| item.as_str())
                .context("missing version")?,
        )?;
        let build = pkg
            .get("metadata")
            .and_then(|m| m.get("chimein"))
            .and_then(|m| m.get("build"))
            .and_then(|item| item.as_integer())
            .context("missing build")?;
        ensure!((1..=9999).contains(&build), "build must be 1..9999");
        Ok(Self { version, build })
    }

    fn short(&self) -> String {
        let v = &self.version;
        format!("{}.{}.{}", v.major, v.minor, v.patch)
    }

    fn check_plist(&self, path: &Path, id: &str) -> Result<()> {
        let info = plist::Value::from_file(path)?;
        let dict = info.as_dictionary().context("expected plist dictionary")?;
        for (key, expected) in [
            ("CFBundleIdentifier", id),
            ("CFBundleShortVersionString", &self.short()),
            ("CFBundleVersion", &self.build.to_string()),
        ] {
            ensure!(
                dict.get(key).and_then(plist::Value::as_string) == Some(expected),
                "{}: expected {key} = {expected}",
                path.display()
            );
        }
        Ok(())
    }

    fn check_tag(&self, tag: &str) -> Result<()> {
        ensure!(
            tag == format!("v{}", self.version),
            "expected v{}",
            self.version
        );
        ensure!(
            git(&["tag", "--list", "v*"])?
                .lines()
                .filter_map(|tag| version(tag.strip_prefix('v')?).ok())
                .all(|v| v < self.version),
            "{tag} must be newer than every existing release tag"
        );
        Ok(())
    }

    fn check_base(&self, sha: &str, through: &str) -> Result<()> {
        check_sha(sha)?;
        let doc = git(&["show", &format!("{sha}:{MANIFEST}")])?.parse::<DocumentMut>()?;
        git(&["merge-base", "--is-ancestor", through, "HEAD"])?;
        let base = if let Some(metadata) = doc["package"].get("metadata") {
            if let Some(last) = metadata
                .get("chimein")
                .and_then(|item| item.get("through"))
                .and_then(|item| item.as_str())
            {
                check_sha(last)?;
                if self.version == Self::read(&doc)?.version {
                    ensure!(
                        last == through,
                        "cannot move the release cursor without a version change"
                    );
                } else {
                    git(&["merge-base", "--is-ancestor", last, through])?;
                }
            }
            Self::read(&doc)?
        } else {
            let xml = git(&["show", &format!("{sha}:apps/macos/Info.plist")])?;
            let info = plist::Value::from_reader_xml(xml.as_bytes())?;
            let dict = info.as_dictionary().context("invalid baseline plist")?;
            let field = |key: &str| {
                dict.get(key)
                    .and_then(plist::Value::as_string)
                    .context("missing baseline version")
            };
            Self {
                version: version(field("CFBundleShortVersionString")?)?,
                build: field("CFBundleVersion")?.parse()?,
            }
        };
        if self != &base {
            ensure!(
                self.version > base.version && self.build > base.build,
                "version and build must both advance from {base:?} or both stay unchanged"
            );
            self.check_tag(&format!("v{}", self.version))?;
        }
        Ok(())
    }
}

fn check_sha(sha: &str) -> Result<()> {
    ensure!(
        sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected full commit SHA"
    );
    Ok(())
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output()?;
    ensure!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn locked_app(doc: &mut DocumentMut) -> Result<&mut Table> {
    let mut entries = doc
        .get_mut("package")
        .and_then(|item| item.as_array_of_tables_mut())
        .context("missing lock packages")?
        .iter_mut()
        .filter(|p| p.get("name").and_then(|item| item.as_str()) == Some("chimein-macos"));
    let app = entries
        .next()
        .context("missing chimein-macos in Cargo.lock")?;
    ensure!(
        entries.next().is_none() && !app.contains_key("source"),
        "expected one local app"
    );
    Ok(app)
}

fn sections(log: &str, current: &Version) -> Result<(String, String)> {
    let mut entries = log.split("\n## ").skip(1);
    let pending = entries
        .next()
        .context("missing Unreleased")?
        .strip_prefix("Unreleased\n")
        .context("first heading must be Unreleased")?;
    let mut previous = None;
    let mut notes = None;
    for entry in entries {
        let (heading, body) = entry.split_once('\n').context("missing changelog text")?;
        let v = version(heading)?;
        ensure!(!body.trim().is_empty(), "empty notes for {v}");
        if let Some(last) = previous {
            ensure!(v < last, "changelog versions must strictly decrease");
        } else {
            ensure!(&v == current, "expected notes for {current}");
            notes = Some(body.trim().to_owned());
        }
        previous = Some(v);
    }
    Ok((
        pending.trim().to_owned(),
        notes.context("missing versioned notes")?,
    ))
}

fn run(root: &Path, args: &[String]) -> Result<()> {
    let mut manifest = fs::read_to_string(root.join(MANIFEST))?.parse::<DocumentMut>()?;
    let release = Release::read(&manifest)?;
    let through = manifest["package"]["metadata"]["chimein"]
        .get("through")
        .and_then(|item| item.as_str())
        .context("missing release cursor")?;
    check_sha(through)?;
    let mut lock = fs::read_to_string(root.join(LOCK))?.parse::<DocumentMut>()?;
    let app = locked_app(&mut lock)?;
    ensure!(
        app.get("version").and_then(|item| item.as_str()) == Some(&release.version.to_string()),
        "stale {LOCK}"
    );
    let plists = [
        (root.join("apps/macos/Info.plist"), APP),
        (root.join("apps/macos/InlineInfo.plist"), INLINE),
    ];
    for (path, id) in &plists {
        release.check_plist(path, id)?;
    }
    let log = fs::read_to_string(root.join(LOG))?;
    let (pending, notes) = sections(&log, &release.version)?;

    match args {
        [cmd] if cmd == "state" => {
            println!("{} {} {through}", release.version, release.build);
            return Ok(());
        }
        [cmd] if cmd == "check" => (),
        [cmd, base] if cmd == "check" => release.check_base(base, through)?,
        [cmd, path] if cmd == "bundle" => {
            let contents = Path::new(path).join("Contents");
            release.check_plist(&contents.join("Info.plist"), APP)?;
            release.check_plist(
                &contents.join("Resources/ChimeIn Inline.app/Contents/Info.plist"),
                INLINE,
            )?;
        }
        [cmd, tag, sha] if cmd == "notes" => {
            check_sha(sha)?;
            ensure!(
                git(&["rev-parse", "HEAD"])?.trim() == sha,
                "expected HEAD at {sha}"
            );
            release.check_tag(tag)?;
            ensure!(
                pending.is_empty(),
                "roll Unreleased into a version before packaging"
            );
            println!("# ChimeIn {tag} for macOS\n\nBuild {} · {sha} · Apple Silicon, macOS 14+\n\n{notes}", release.build);
            return Ok(());
        }
        [cmd, text] if cmd == "set" || cmd == "auto-set" => {
            let next = Release {
                version: version(text)?,
                build: release.build + 1,
            };
            ensure!(
                next.version > release.version && next.build <= 9999,
                "expected a newer version and available build number"
            );
            next.check_tag(&format!("v{text}"))?;
            let log = if cmd == "auto-set" && pending.is_empty() {
                let generated = io::read_to_string(io::stdin())?;
                ensure!(!generated.trim().is_empty(), "missing generated notes");
                log.replacen("\n## Unreleased\n", &format!("\n## Unreleased\n\n{}\n", generated.trim()), 1)
            } else {
                ensure!(!pending.is_empty(), "add notes under Unreleased first");
                log
            };
            let head = git(&["rev-parse", "HEAD"])?;
            check_sha(head.trim())?;
            manifest["package"]["metadata"]["chimein"]["through"] = value(head.trim());
            manifest["package"]["version"] = value(text.as_str());
            manifest["package"]["metadata"]["chimein"]["build"] = value(next.build);
            app["version"] = value(text.as_str());
            let mut edits = vec![
                (root.join(MANIFEST), manifest.to_string()),
                (root.join(LOCK), lock.to_string()),
                (
                    root.join(LOG),
                    log.replacen(
                        "\n## Unreleased\n",
                        &format!("\n## Unreleased\n\n## {text}\n"),
                        1,
                    ),
                ),
            ];
            for (path, _) in plists {
                let mut xml = fs::read_to_string(&path)?;
                for (key, old, new) in [
                    (
                        "CFBundleVersion",
                        release.build.to_string(),
                        next.build.to_string(),
                    ),
                    ("CFBundleShortVersionString", release.short(), next.short()),
                ] {
                    let prefix = format!("<key>{key}</key><string>");
                    let original = format!("{prefix}{old}</string>");
                    ensure!(
                        xml.matches(&original).count() == 1,
                        "expected one inline {key}"
                    );
                    xml = xml.replace(&original, &format!("{prefix}{new}</string>"));
                }
                edits.push((path, xml));
            }
            for (path, content) in edits {
                fs::write(path, content)?;
            }
            return run(root, &["check".into()]);
        }
        _ => bail!("expected check [BASE_SHA] | state | set VERSION | auto-set VERSION | notes TAG SHA | bundle APP"),
    }
    println!(
        "v{} (macOS {}, build {})",
        release.version,
        release.short(),
        release.build
    );
    Ok(())
}

fn main() -> Result<()> {
    run(Path::new("."), &env::args().skip(1).collect::<Vec<_>>())
}
