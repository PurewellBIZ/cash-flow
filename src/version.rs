use std::{path::Path, process::Command};

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .map_err(|error| format!("Git 실행 실패: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} 실패: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|error| format!("Git 출력 인코딩 오류: {error}"))
}

fn is_version_tag(tag: &str) -> bool {
    let Some(version) = tag.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<_> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(crate) fn version(repo: &Path) -> Result<String, String> {
    let tags = git(repo, &["tag", "--list"])?;
    let tags: Vec<_> = tags.lines().filter(|tag| is_version_tag(tag)).collect();
    if tags.is_empty() {
        return Err("vX.Y.Z 형식의 Git 버전 태그가 없습니다.".into());
    }
    let mut args = vec!["describe", "--tags", "--abbrev=0"];
    for tag in tags {
        args.extend(["--match", tag]);
    }
    let tag = git(repo, &args)?;
    tag.strip_prefix('v')
        .map(str::to_owned)
        .ok_or_else(|| format!("Git 버전 태그가 올바르지 않습니다: {tag}"))
}

#[cfg(not(test))]
pub(crate) fn watch_git(repo: &Path) -> Result<(), String> {
    let common = git(repo, &["rev-parse", "--git-common-dir"])?;
    println!("cargo:rerun-if-changed={common}");
    for name in ["HEAD", "refs/tags", "packed-refs", "shallow"] {
        let path = git(repo, &["rev-parse", "--git-path", name])?;
        if repo.join(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let head = git(repo, &["rev-parse", "--symbolic-full-name", "HEAD"])?;
    if head.starts_with("refs/") {
        let path = git(repo, &["rev-parse", "--git-path", &head])?;
        if repo.join(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numeric_three_part_tags_are_versions() {
        for tag in ["v0.0.1", "v123.45.6"] {
            assert!(is_version_tag(tag));
        }
        for tag in ["1.2.3", "v1.2", "v1.2.3-rc1", "v1.2.3.4", "v1..3"] {
            assert!(!is_version_tag(tag));
        }
    }

    #[test]
    fn finds_nearest_valid_ancestor_tag_and_rejects_missing_tags() {
        let directory = std::env::temp_dir().join(format!(
            "cash-flow-version-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let run = |args: &[&str]| git(&directory, args).unwrap();
        run(&["init", "-q"]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "first",
            "-m",
            "Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>",
        ]);
        assert!(version(&directory).is_err());
        run(&["tag", "v1.2.3"]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "second",
            "-m",
            "Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>",
        ]);
        run(&["tag", "v9.9.9-rc1"]);
        assert_eq!(version(&directory).unwrap(), "1.2.3");
        run(&["tag", "v2.0.0"]);
        assert_eq!(version(&directory).unwrap(), "2.0.0");
        std::fs::remove_dir_all(&directory).unwrap();
        assert!(version(&directory).is_err());
    }
}
