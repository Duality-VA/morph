// Generates the deterministic bill, office, games and projects fixture folders.
//
// Run with `cargo run -p morph --example demo_fixtures`. Every value is
// invented; the generated files are committed so the tests need no generator.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, dictionary};
use sha1::{Digest, Sha1};

/// Writes every generated fixture below `root`.
pub fn generate(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    write_bills(&root.join("bills"))?;
    write_office(&root.join("office"))?;
    write_games(&root.join("games"))?;
    write_projects(root)?;
    Ok(())
}

#[cfg(not(test))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/demo");
    generate(&root)
}

/// The commit time every fixture uses: 2024-01-01T00:00:00Z.
const REPO_SECONDS: i64 = 1_704_067_200;
/// The modified time of each working-tree file, in milliseconds.
const FILE_MS: i64 = REPO_SECONDS * 1000 + 30_000;
/// The modified time of each index, later than every clean working file.
const INDEX_MS: i64 = FILE_MS + 60_000;

/// The nine repositories of PD-31, each built with real git.
fn write_projects(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let out = root.join("projects-src");
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(&out)?;
    let mut mtimes: BTreeMap<String, i64> = BTreeMap::new();

    // clean-notes: every entry matches its index record.
    let repo = start_repo(&out, "clean-notes", &[("notes.txt", "Buy paper\n")])?;
    finish_repo(&repo, &mut mtimes, "clean-notes", Dirty::No)?;

    // dirty-size: a tracked file changed in length.
    let repo = start_repo(&out, "dirty-size", &[("notes.txt", "Buy paper\n")])?;
    let changed = repo.join("notes.txt");
    set_file_time(&repo, &mut mtimes, "dirty-size")?;
    fs::write(&changed, "Buy paper and ink\n")?;
    set_mtime(&changed, INDEX_MS)?;
    finish_dirty(&repo, &mut mtimes, "dirty-size", Dirty::Yes)?;

    // dirty-content: the same length, so only the hash finds the change.
    let repo = start_repo(&out, "dirty-content", &[("notes.txt", "Buy paper\n")])?;
    set_file_time(&repo, &mut mtimes, "dirty-content")?;
    fs::write(repo.join("notes.txt"), "Buy paper!\n")?;
    set_mtime(&repo.join("notes.txt"), INDEX_MS)?;
    finish_dirty(&repo, &mut mtimes, "dirty-content", Dirty::Yes)?;

    // detached-tool: HEAD names the commit, not a branch.
    let repo = start_repo(&out, "detached-tool", &[("tool.txt", "run me\n")])?;
    set_file_time(&repo, &mut mtimes, "detached-tool")?;
    refresh_index(&repo)?;
    let head = git(&repo, &["rev-parse", "HEAD"])?;
    fs::write(repo.join(".git/HEAD"), format!("{}\n", head.trim()))?;
    finish_dirty(&repo, &mut mtimes, "detached-tool", Dirty::No)?;

    // packed-only: the branch ref lives only in packed-refs.
    let repo = start_repo(&out, "packed-only", &[("readme.txt", "packed\n")])?;
    set_file_time(&repo, &mut mtimes, "packed-only")?;
    refresh_index(&repo)?;
    git(&repo, &["pack-refs", "--all", "--prune"])?;
    finish_dirty(&repo, &mut mtimes, "packed-only", Dirty::No)?;

    // index-v4: the index uses version 4 path compression.
    let repo = start_repo(&out, "index-v4", &[("readme.txt", "v4\n")])?;
    set_file_time(&repo, &mut mtimes, "index-v4")?;
    refresh_index(&repo)?;
    git(&repo, &["update-index", "--index-version", "4"])?;
    finish_dirty(&repo, &mut mtimes, "index-v4", Dirty::No)?;

    // gitfile-inside: `.git` is a file pointing at a folder in the subfolder.
    let repo = start_repo(&out, "gitfile-inside", &[("readme.txt", "inside\n")])?;
    set_file_time(&repo, &mut mtimes, "gitfile-inside")?;
    commit_meta(&repo)?;
    let mut expected = expected_values(&repo.join("git-meta"))?;
    expected.dirty = "no".to_owned();
    write_expected(&repo, &expected)?;
    let index = repo.join("git-meta/index");
    mtimes.insert("gitfile-inside/git-meta/index".to_owned(), INDEX_MS);
    patch_index(&index)?;
    set_mtime(&index, INDEX_MS)?;
    canonical_config(&repo.join("git-meta"))?;
    trim_git_dir(&repo.join("git-meta"))?;
    fs::write(repo.join(".git"), "gitdir: git-meta\n")?;
    fs::rename(repo.join(".git"), repo.join("dot-git"))?;

    // gitfile-outside: the target leaves the subfolder, so every cell is `?`.
    let repo = out.join("gitfile-outside");
    fs::create_dir_all(&repo)?;
    fs::write(repo.join("readme.txt"), "outside\n")?;
    fs::write(repo.join(".git"), "gitdir: ../outside-git\n")?;
    fs::write(
        repo.join("expected.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "branch": "?",
            "commit": "?",
            "last_time": serde_json::Value::Null,
            "last_message": serde_json::Value::Null,
            "dirty": "?",
        }))?,
    )?;
    fs::rename(repo.join(".git"), repo.join("dot-git"))?;

    // plain-folder: no git at all, so every cell stays empty.
    let repo = out.join("plain-folder");
    fs::create_dir_all(&repo)?;
    fs::write(repo.join("readme.txt"), "no git here\n")?;
    fs::write(
        repo.join("expected.json"),
        serde_json::to_string_pretty(&serde_json::json!({ "git": false }))?,
    )?;

    fs::write(
        out.join("mtimes.json"),
        serde_json::to_string_pretty(&mtimes)?,
    )?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dirty {
    Yes,
    No,
}

struct Expected {
    branch: String,
    commit: String,
    last_time: Option<i64>,
    last_message: Option<String>,
    dirty: String,
}

fn start_repo(
    root: &Path,
    name: &str,
    files: &[(&str, &str)],
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let repo = root.join(name);
    fs::create_dir_all(&repo)?;
    for (file, content) in files {
        fs::write(repo.join(file), content)?;
    }
    git(&repo, &["init", "-q", "-b", "main"])?;
    git(&repo, &["config", "user.name", "Morph Fixture"])?;
    git(&repo, &["config", "user.email", "fixture@example.invalid"])?;
    let date = format!("{REPO_SECONDS} +0000");
    git_with_dates(&repo, &["add", "-A"], &date)?;
    git_with_dates(&repo, &["commit", "-q", "-m", "Initial commit"], &date)?;
    Ok(repo)
}

fn git(repo: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git").current_dir(repo).args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn git_with_dates(
    repo: &Path,
    args: &[&str],
    date: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .env("GIT_AUTHOR_NAME", "Morph Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Morph Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn refresh_index(repo: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let _ = Command::new("git")
        .current_dir(repo)
        .args(["update-index", "--refresh"])
        .output()?;
    Ok(())
}

/// Sets a deterministic modified time on every working file and records it.
fn set_file_time(
    repo: &Path,
    mtimes: &mut BTreeMap<String, i64>,
    repo_name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = Vec::new();
    collect_files(repo, &mut paths)?;
    for path in paths {
        let millis = FILE_MS;
        set_mtime(&path, millis)?;
        let relative = path
            .strip_prefix(repo)?
            .to_string_lossy()
            .replace('\\', "/");
        mtimes.insert(format!("{repo_name}/{relative}"), millis);
    }
    Ok(())
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if entry.file_type()?.is_dir() {
            collect_files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn set_mtime(path: &Path, millis: i64) -> Result<(), Box<dyn std::error::Error>> {
    let time = UNIX_EPOCH + Duration::from_millis(millis.unsigned_abs());
    fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(time)?;
    Ok(())
}

fn finish_repo(
    repo: &Path,
    mtimes: &mut BTreeMap<String, i64>,
    name: &str,
    dirty: Dirty,
) -> Result<(), Box<dyn std::error::Error>> {
    set_file_time(repo, mtimes, name)?;
    refresh_index(repo)?;
    finish_dirty(repo, mtimes, name, dirty)
}

/// Writes a git config that does not depend on the platform's defaults.
/// Removes the parts the Projects_Example never reads and whose zlib bytes can
/// differ between the git builds on Linux and Windows.
fn trim_git_dir(git_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for name in ["objects", "hooks"] {
        let path = git_dir.join(name);
        if path.exists() {
            fs::remove_dir_all(path)?;
        }
    }
    Ok(())
}

fn canonical_config(git_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(
        git_dir.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n",
    )?;
    Ok(())
}

fn finish_dirty(
    repo: &Path,
    mtimes: &mut BTreeMap<String, i64>,
    name: &str,
    dirty: Dirty,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut expected = expected_values(&repo.join(".git"))?;
    expected.dirty = match dirty {
        Dirty::Yes => "yes",
        Dirty::No => "no",
    }
    .to_owned();
    write_expected(repo, &expected)?;
    let index = repo.join(".git/index");
    record_index(&index, mtimes, &format!("{name}/.git/index"))?;
    patch_index(&index)?;
    set_mtime(&index, INDEX_MS)?;
    canonical_config(&repo.join(".git"))?;
    trim_git_dir(&repo.join(".git"))?;
    fs::rename(repo.join(".git"), repo.join("dot-git"))?;
    Ok(())
}

fn record_index(
    index: &Path,
    mtimes: &mut BTreeMap<String, i64>,
    key: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    mtimes.insert(key.to_owned(), INDEX_MS);
    let _ = index;
    Ok(())
}

/// Reads HEAD, the ref, the reflog and the repository config to record what
/// the scraper must find.
fn expected_values(git: &Path) -> Result<Expected, Box<dyn std::error::Error>> {
    let head = fs::read_to_string(git.join("HEAD"))?;
    let head = head.trim();
    let (branch, commit) = if let Some(name) = head.strip_prefix("ref: refs/heads/") {
        let branch = name.to_owned();
        let mut commit = fs::read_to_string(git.join("refs/heads").join(name))
            .ok()
            .and_then(|text| text.split_whitespace().next().map(str::to_owned));
        if commit.is_none() {
            commit = fs::read_to_string(git.join("packed-refs"))
                .ok()
                .and_then(|text| packed_ref(&text, &branch));
        }
        let commit = commit.ok_or("the branch has no commit")?;
        (branch, commit)
    } else {
        (
            format!("detached {}", &head[..7.min(head.len())]),
            head.to_owned(),
        )
    };
    let log = fs::read_to_string(git.join("logs/HEAD")).unwrap_or_default();
    let last = log.lines().last().unwrap_or_default();
    let (last_time, last_message) =
        last.split_once('\t')
            .map_or((None, None), |(left, message)| {
                let seconds = left
                    .split('>')
                    .next_back()
                    .and_then(|tail| tail.split_whitespace().next())
                    .and_then(|value| value.parse::<i64>().ok());
                (
                    seconds.map(|seconds| seconds * 1000),
                    Some(message.to_owned()),
                )
            });
    Ok(Expected {
        branch,
        commit,
        last_time,
        last_message,
        dirty: String::new(),
    })
}

fn packed_ref(text: &str, branch: &str) -> Option<String> {
    for line in text.lines() {
        let Some((hash, name)) = line.split_once(' ') else {
            continue;
        };
        if name == format!("refs/heads/{branch}") {
            return Some(hash.to_owned());
        }
    }
    None
}

fn write_expected(repo: &Path, expected: &Expected) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(
        repo.join("expected.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "branch": expected.branch,
            "commit": &expected.commit[..7.min(expected.commit.len())],
            "last_time": expected.last_time,
            "last_message": expected.last_message,
            "dirty": expected.dirty,
        }))?,
    )?;
    Ok(())
}

/// Turns a normal repository into one whose git data lives in `git-meta`.
fn commit_meta(repo: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::rename(repo.join(".git"), repo.join("git-meta"))?;
    Ok(())
}

/// Zeroes the stat fields git cannot make deterministic and rewrites the
/// trailing SHA-1, so the committed index is byte-equal across runs.
fn patch_index(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = fs::read(path)?;
    if bytes.len() < 32 || &bytes[0..4] != b"DIRC" {
        return Ok(());
    }
    let version = u32::from_be_bytes(bytes[4..8].try_into()?);
    let count = u32::from_be_bytes(bytes[8..12].try_into()?) as usize;
    let oid_len = 20;
    let mut pos = 12;
    for _ in 0..count {
        let start = pos;
        if pos + 62 + oid_len > bytes.len() {
            return Ok(());
        }
        // ctime, dev, ino, uid and gid are machine-specific. The mtime is
        // written as the deterministic fixture time every clean file carries.
        for (from, to) in [(0, 8), (16, 24), (28, 36)] {
            bytes[start + from..start + to].fill(0);
        }
        let seconds = (FILE_MS / 1000) as u32;
        let nanos = (FILE_MS % 1000) as u32 * 1_000_000;
        bytes[start + 8..start + 12].copy_from_slice(&seconds.to_be_bytes());
        bytes[start + 12..start + 16].copy_from_slice(&nanos.to_be_bytes());
        let flags = u16::from_be_bytes(bytes[start + 60..start + 62].try_into()?);
        pos = start + 62 + oid_len;
        if flags & 0x4000 != 0 {
            pos += 2;
        }
        if version == 4 {
            while pos < bytes.len() && bytes[pos] & 0x80 != 0 {
                pos += 1;
            }
            pos += 1;
            while pos < bytes.len() && bytes[pos] != 0 {
                pos += 1;
            }
            pos += 1;
        } else {
            while pos < bytes.len() && bytes[pos] != 0 {
                pos += 1;
            }
            pos += 1;
            let length = pos - start;
            pos = start + length.div_ceil(8) * 8;
        }
    }
    if bytes.len() < oid_len {
        return Ok(());
    }
    let digest = Sha1::digest(&bytes[..bytes.len() - oid_len]);
    let end = bytes.len();
    bytes[end - oid_len..].copy_from_slice(&digest);
    fs::write(path, bytes)?;
    Ok(())
}

/// Invented games, one folder each, with a geometric poster and a descriptor.
const GAMES: &[(&str, &str, &str, &str)] = &[
    ("glass-harbour", "Glass Harbour", "Mira Vale Studio", "2024"),
    ("paper-orbit", "Paper Orbit", "Nine Lanterns", "2025"),
    ("quiet-signal", "Quiet Signal", "Tessellate Games", "2023"),
    ("copper-garden", "Copper Garden", "Fern & Flint", "2026"),
    ("night-ferry", "Night Ferry", "Low Tide Works", "2022"),
    ("small-comet", "Small Comet", "Half Moon Lab", "2025"),
    ("amber-relay", "Amber Relay", "Signal House", "2024"),
];

fn write_games(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root)?;
    for (index, &(slug, title, creator, year)) in GAMES.iter().enumerate() {
        let folder = root.join(slug);
        fs::create_dir_all(&folder)?;
        write_poster(&folder.join("poster.png"), index)?;
        let info = serde_json::json!({
            "title": title,
            "creator": creator,
            "year": year,
            "uri": format!("https://example.org/games/{slug}"),
        });
        fs::write(
            folder.join("info.json"),
            serde_json::to_string_pretty(&info)?,
        )?;
        if index % 2 == 0 {
            fs::write(
                folder.join("README.md"),
                format!(
                    "# {title}\n\nAn invented game for the fixture folder. \
                     Everything here, including the name and the studio, is made up.\n"
                ),
            )?;
        }
    }
    Ok(())
}

/// A deterministic 320x200 poster: a coloured field, a band and a disc.
fn write_poster(path: &Path, index: usize) -> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageFormat, Rgba, RgbaImage};
    let palette = [
        ([24, 38, 58, 255], [232, 168, 74, 255], [246, 242, 232, 255]),
        ([46, 26, 42, 255], [196, 92, 112, 255], [250, 226, 190, 255]),
        (
            [18, 52, 46, 255],
            [108, 188, 142, 255],
            [238, 244, 238, 255],
        ),
        ([52, 42, 22, 255], [226, 186, 92, 255], [250, 246, 236, 255]),
        (
            [26, 30, 52, 255],
            [120, 136, 220, 255],
            [238, 240, 250, 255],
        ),
        ([44, 22, 22, 255], [214, 122, 86, 255], [250, 238, 228, 255]),
        ([20, 40, 40, 255], [96, 176, 178, 255], [234, 246, 246, 255]),
    ];
    let (background, band, disc) = palette[index % palette.len()];
    let mut image = RgbaImage::from_pixel(320, 200, Rgba(background));
    let band_top = 120 + (index as u32 % 3) * 12;
    for y in band_top..band_top + 36 {
        for x in 0..320 {
            image.put_pixel(x, y, Rgba(band));
        }
    }
    let (cx, cy, radius) = (80 + (index as i32 % 4) * 48, 80, 44_u32);
    for y in 0..200_u32 {
        for x in 0..320_u32 {
            let dx = x as i32 - cx;
            let dy = y as i32 - cy;
            if (dx * dx + dy * dy) as u32 <= radius * radius {
                image.put_pixel(x, y, Rgba(disc));
            }
        }
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    fs::write(path, bytes.into_inner())?;
    Ok(())
}

fn write_bills(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root)?;
    for &(name, vendor, invoice, amount, currency, issue, due, paid, layout) in BILLS {
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let created = rust_xlsxwriter::ExcelDateTime::from_ymd(2026, 1, 1)?;
        workbook
            .set_properties(&rust_xlsxwriter::DocProperties::new().set_creation_datetime(&created));
        let sheet = workbook.add_worksheet();
        sheet.set_name("Invoice")?;
        if layout == Layout::Labels {
            let rows: [(&str, &str); 7] = [
                ("Vendor", vendor),
                ("Invoice no", invoice),
                ("Amount due", amount),
                ("Currency", currency),
                ("Issue date", issue),
                ("Due date", due),
                ("Paid", paid),
            ];
            for (row, (label, value)) in rows.iter().enumerate() {
                sheet.write_string(row as u32, 0, *label)?;
                sheet.write_string(row as u32, 1, *value)?;
            }
        } else {
            sheet.write_string(0, 0, "Supplier")?;
            sheet.write_string(0, 1, "Reference")?;
            sheet.write_string(0, 2, "Total")?;
            sheet.write_string(0, 3, "Payment due")?;
            sheet.write_string(1, 0, vendor)?;
            sheet.write_string(1, 1, invoice)?;
            sheet.write_string(1, 2, amount)?;
            sheet.write_string(1, 3, due)?;
            sheet.write_string(3, 0, "Currency")?;
            sheet.write_string(3, 1, currency)?;
            sheet.write_string(4, 0, "Issued")?;
            sheet.write_string(4, 1, issue)?;
            sheet.write_string(5, 0, "Settled")?;
            sheet.write_string(5, 1, paid)?;
        }
        let path = root.join(format!("{name}.xlsx"));
        workbook.save(&path)?;
        normalize_zip(&path)?;
    }
    Ok(())
}

/// The ZIP options every generated container uses, so its central directory is
/// byte-equal on Linux and Windows.
fn fixed_zip_options() -> Result<zip::write::SimpleFileOptions, Box<dyn std::error::Error>> {
    let time = zip::DateTime::from_date_and_time(2026, 1, 1, 0, 0, 0)?;
    Ok(zip::write::SimpleFileOptions::default()
        .last_modified_time(time)
        .system(zip::System::Unix))
}

/// Rewrites a ZIP container with one fixed timestamp, so the workbook bytes
/// are equal across generator runs.
fn normalize_zip(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let temporary = path.with_extension("normalized");
    let output = fs::File::create(&temporary)?;
    let mut writer = zip::ZipWriter::new(output);
    let time = zip::DateTime::from_date_and_time(2026, 1, 1, 0, 0, 0)?;
    for index in 0..archive.len() {
        let mut member = archive.by_index(index)?;
        let name = member.name()?.into_owned();
        let compression = member.compression();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes)?;
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(compression)
            .last_modified_time(time)
            .system(zip::System::Unix);
        writer.start_file(name, options)?;
        writer.write_all(&bytes)?;
    }
    writer.finish()?;
    fs::rename(temporary, path)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Labels,
    Table,
}

#[allow(clippy::type_complexity)]
const BILLS: &[(&str, &str, &str, &str, &str, &str, &str, &str, Layout)] = &[
    (
        "bill-01-northwind",
        "Northwind Paper Co.",
        "NP-2026-0117",
        "1250.50",
        "EUR",
        "2026-11-01",
        "2026-11-20",
        "no",
        Layout::Labels,
    ),
    (
        "bill-02-contoso",
        "Contoso Ink",
        "CI-8841",
        "89.90",
        "EUR",
        "2026-11-05",
        "2026-12-19",
        "yes",
        Layout::Labels,
    ),
    (
        "bill-03-fabrikam",
        "Fabrikam Office",
        "FO-102",
        "430.00",
        "USD",
        "2026-10-29",
        "2026-11-28",
        "no",
        Layout::Labels,
    ),
    (
        "bill-04-lucerne",
        "Lucerne Print",
        "LP-77",
        "212.40",
        "CHF",
        "2026-11-12",
        "2026-12-12",
        "yes",
        Layout::Labels,
    ),
    (
        "bill-05-aurora",
        "Aurora Supplies",
        "AS-2026-33",
        "640.00",
        "EUR",
        "2026-11-18",
        "2026-12-03",
        "no",
        Layout::Labels,
    ),
    (
        "bill-06-bluepeak",
        "Bluepeak Ltd",
        "BP-5091",
        "1099.99",
        "GBP",
        "2026-11-02",
        "2026-11-30",
        "no",
        Layout::Table,
    ),
    (
        "bill-07-maple",
        "Maple & Co",
        "MC-842",
        "75.25",
        "EUR",
        "2026-11-20",
        "2026-12-20",
        "yes",
        Layout::Table,
    ),
    (
        "bill-08-solstice",
        "Solstice Systems",
        "SS-2026-9",
        "3150.00",
        "USD",
        "2026-11-21",
        "2026-12-01",
        "no",
        Layout::Table,
    ),
];

fn write_office(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root)?;
    write_pdf(&root.join("report.pdf"))?;
    write_docx(&root.join("memo.docx"))?;
    fs::write(
        root.join("photo.jpg"),
        jpeg(640, 480, 1, "MorphCam", "X2 Pro", "2026:11:20 10:00:00"),
    )?;
    fs::write(
        root.join("rotated.jpg"),
        jpeg(320, 200, 6, "FieldPhone", "Pocket 7", "2026:10:02 08:15:30"),
    )?;
    fs::write(
        root.join("data.csv"),
        "item;quantity;price\nPaper;12;4.50\nInk;3;19.90\n",
    )?;
    fs::write(root.join("random.xyz"), pseudo_random(1024))?;
    write_zip(&root.join("bundle.zip"))?;
    fs::write(
        root.join("README.md"),
        "# Demo office fixtures\n\nAll names, amounts and dates in this folder are invented for the tests.\n",
    )?;
    Ok(())
}

fn write_pdf(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let font_id = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Courier",
    });
    let resources_id = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let mut kids = Vec::new();
    for page in 1..=3 {
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 18.into()]),
                Operation::new("Td", vec![72.into(), 700.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(format!(
                        "Quarterly report, page {page}"
                    ))],
                ),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id = document.add_object(Stream::new(
            dictionary! {},
            content.encode().expect("the content encodes"),
        ));
        let page_id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
        });
        kids.push(page_id.into());
    }
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => 3,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        }),
    );
    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    let info_id = document.add_object(dictionary! {
        "Title" => Object::string_literal("Quarterly Report"),
        "Author" => Object::string_literal("Ada Lovelace"),
        "CreationDate" => Object::string_literal("D:20261120093000Z"),
    });
    document.trailer.set("Root", catalog_id);
    document.trailer.set("Info", info_id);
    document.save(path)?;
    Ok(())
}

fn write_docx(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = fixed_zip_options()?;
    let document = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<w:body><w:p><w:r><w:t>Monthly memo</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>The office order ships on 20 November.</w:t></w:r></w:p>"#,
        r#"</w:body></w:document>"#
    );
    let core = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<cp:coreProperties xmlns:cp="cp" xmlns:dc="dc" xmlns:dcterms="dcterms">"#,
        r#"<dc:title>Finance Memo</dc:title><dc:creator>Grace Hopper</dc:creator>"#,
        r#"<dcterms:created>2026-11-19T14:05:00Z</dcterms:created>"#,
        r#"</cp:coreProperties>"#
    );
    for (name, text) in [
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document),
        ("docProps/core.xml", core),
    ] {
        writer.start_file(name, options)?;
        writer.write_all(text.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}

fn write_zip(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = fixed_zip_options()?;
    for (name, text) in [("notes/a.txt", "alpha\n"), ("notes/b.txt", "beta\n")] {
        writer.start_file(name, options)?;
        writer.write_all(text.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}

fn pseudo_random(length: usize) -> Vec<u8> {
    let mut state = 0x5EED_u64;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) as u8
        })
        .collect()
}

fn jpeg(
    width: u32,
    height: u32,
    orientation: u16,
    make: &str,
    model: &str,
    taken: &str,
) -> Vec<u8> {
    let tiff = exif_tiff(orientation, make, model, taken);
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&[0xFF, 0xE1]);
    let payload = 2 + 6 + tiff.len();
    out.extend_from_slice(&(payload as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&[0x03, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn exif_tiff(orientation: u16, make: &str, model: &str, taken: &str) -> Vec<u8> {
    let make_bytes = format!("{make}\0");
    let model_bytes = format!("{model}\0");
    let taken_bytes = format!("{taken}\0");
    let ifd0_end = 8 + 2 + 4 * 12 + 4;
    let exif_end = ifd0_end + 2 + 12 + 4;
    let make_offset = exif_end;
    let model_offset = make_offset + make_bytes.len();
    let taken_offset = model_offset + model_bytes.len();

    let mut out = Vec::new();
    out.extend_from_slice(b"II*\0");
    out.extend_from_slice(&8_u32.to_le_bytes());
    out.extend_from_slice(&4_u16.to_le_bytes());
    entry(
        &mut out,
        0x010F,
        2,
        make_bytes.len() as u32,
        make_offset as u32,
    );
    entry(
        &mut out,
        0x0110,
        2,
        model_bytes.len() as u32,
        model_offset as u32,
    );
    entry_inline(&mut out, 0x0112, 3, 1, [orientation as u8, 0, 0, 0]);
    entry(&mut out, 0x8769, 4, 1, ifd0_end as u32);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    entry(
        &mut out,
        0x9003,
        2,
        taken_bytes.len() as u32,
        taken_offset as u32,
    );
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(make_bytes.as_bytes());
    out.extend_from_slice(model_bytes.as_bytes());
    out.extend_from_slice(taken_bytes.as_bytes());
    out
}

fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
}

fn entry_inline(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value);
}
