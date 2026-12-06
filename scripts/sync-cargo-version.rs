use std::{env, fs};

#[path = "../src/version.rs"]
#[allow(dead_code)]
mod version;

fn main() {
    if let Err(error) = sync_manifest() {
        eprintln!("Cargo 버전 동기화 실패: {error}");
        std::process::exit(1);
    }
}

fn sync_manifest() -> Result<(), String> {
    let root = env::current_dir().map_err(|error| format!("현재 경로 확인 실패: {error}"))?;
    let version = version::version(&root)?;
    let manifest = root.join("Cargo.toml");
    let contents =
        fs::read_to_string(&manifest).map_err(|error| format!("Cargo.toml 읽기 실패: {error}"))?;
    let updated = set_package_version(&contents, &version)?;

    if updated != contents {
        fs::write(&manifest, updated).map_err(|error| format!("Cargo.toml 쓰기 실패: {error}"))?;
        println!("Cargo.toml package.version을 {version}으로 갱신했다.");
    }
    Ok(())
}

fn set_package_version(contents: &str, version: &str) -> Result<String, String> {
    let mut result = String::with_capacity(contents.len());
    let mut in_package = false;
    let mut updated = false;

    for line in contents.split_inclusive('\n') {
        let section = line.trim();
        if section.starts_with('[') && section.ends_with(']') {
            in_package = section == "[package]";
        }

        if in_package && !updated {
            let code = line.split('#').next().unwrap_or_default();
            if let Some((key, _)) = code.split_once('=') {
                if key.trim() == "version" {
                    let equals = code.find('=').expect("key-value pair has equals");
                    let value = &line[equals + 1..];
                    let quote_start = value
                        .find(|character: char| !character.is_whitespace())
                        .ok_or("Cargo.toml package.version 값이 비어 있다.")?;
                    let quote = value.as_bytes()[quote_start] as char;
                    if quote != '"' && quote != '\'' {
                        return Err("Cargo.toml package.version은 문자열이어야 한다.".into());
                    }
                    let value_start = equals + 1 + quote_start + 1;
                    let closing_quote = line[value_start..]
                        .find(quote)
                        .map(|offset| value_start + offset)
                        .ok_or("Cargo.toml package.version 문자열이 닫히지 않았다.")?;

                    result.push_str(&line[..value_start]);
                    result.push_str(version);
                    result.push_str(&line[closing_quote..]);
                    updated = true;
                    continue;
                }
            }
        }

        result.push_str(line);
    }

    if !updated {
        return Err("Cargo.toml [package].version을 찾을 수 없다.".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_only_package_version_and_preserves_formatting() {
        let manifest = "[package]\r\nname = \"cash-flow\"\r\nversion = '0.1.0' # package\r\n\r\n[dependencies]\nexample = { version = \"0.1.0\" }\n";
        let updated = set_package_version(manifest, "1.2.3").unwrap();

        assert_eq!(
            updated,
            "[package]\r\nname = \"cash-flow\"\r\nversion = '1.2.3' # package\r\n\r\n[dependencies]\nexample = { version = \"0.1.0\" }\n"
        );
    }

    #[test]
    fn errors_when_package_version_is_missing() {
        assert!(set_package_version("[package]\nname = \"cash-flow\"\n", "1.2.3").is_err());
    }
}
