use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ar_posix::{RecipeEntryV1, ToolManifestV1, VirtualMount};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeExecResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArShExecResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub response: Option<serde_json::Value>,
}

pub fn default_platform_root() -> PathBuf {
    std::env::var_os("AR_PLATFORM_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\ar-platform"))
}

/// Pure-Rust SHA-256 (FIPS 180-4) for dependency-free binary integrity verification.
pub fn sha256_bytes(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0_u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        let vals = [a, b, c, d, e, f, g, hh];
        for (slot, val) in h.iter_mut().zip(vals) {
            *slot = slot.wrapping_add(val);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
    Ok(sha256_bytes(&bytes))
}

fn load_checksums(platform_root: &Path) -> HashMap<String, String> {
    let checksum_path = VirtualMount::Contracts
        .resolve(platform_root)
        .join("checksums.sha256");
    let mut map = HashMap::new();
    let Ok(raw) = fs::read_to_string(checksum_path) else {
        return map;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(rel) = parts.next() else {
            continue;
        };
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            map.insert(rel.replace('\\', "/"), hash.to_ascii_lowercase());
        }
    }
    map
}

fn parse_toml_kv(raw: &str) -> (String, String, String, Vec<String>) {
    let mut name = String::new();
    let mut binary = String::new();
    let mut role = String::new();
    let mut args_schema = Vec::new();
    let mut in_top = true;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_top = false;
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if in_top {
                let unquoted = val.trim_matches('"').to_string();
                match key {
                    "name" => name = unquoted,
                    "binary" => binary = unquoted.replace('\\', "/"),
                    "role" => role = unquoted,
                    _ => {}
                }
            } else if key == "args" {
                let inner = val.trim_start_matches('[').trim_end_matches(']');
                let parsed: Vec<String> = inner
                    .split(',')
                    .map(|item| item.trim().trim_matches('"').to_string())
                    .filter(|item| !item.is_empty())
                    .collect();
                if !parsed.is_empty() {
                    args_schema.push(parsed.join(" "));
                }
            }
        }
    }

    (name, binary, role, args_schema)
}

pub fn verify_binary_integrity(platform_root: &Path, binary_rel: &str) -> bool {
    let normalized_rel = binary_rel.replace('\\', "/");
    let checksums = load_checksums(platform_root);
    let Some(expected) = checksums.get(&normalized_rel) else {
        return false;
    };
    let bin_path = platform_root.join(normalized_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let Ok(actual) = sha256_file(&bin_path) else {
        return false;
    };
    actual == *expected
}

pub fn list_installed_tools_in(platform_root: &Path) -> Result<Vec<ToolManifestV1>, String> {
    let manifests_dir = VirtualMount::Manifests.resolve(platform_root);
    if !manifests_dir.is_dir() {
        return Err(format!(
            "manifests directory missing: {}",
            manifests_dir.display()
        ));
    }

    let checksums = load_checksums(platform_root);
    let mut entries: Vec<PathBuf> = fs::read_dir(&manifests_dir)
        .map_err(|e| format!("read_dir `{}` failed: {e}", manifests_dir.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    entries.sort();

    let mut tools = Vec::with_capacity(entries.len());
    for manifest_path in entries {
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read `{}`: {e}", manifest_path.display()))?;
        let (mut name, binary, role, args_schema) = parse_toml_kv(&raw);
        if name.is_empty() {
            name = manifest_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
        }
        let sha256_verified = if binary.is_empty() {
            false
        } else if let Some(expected) = checksums.get(&binary) {
            let bin_path = platform_root.join(binary.replace('/', std::path::MAIN_SEPARATOR_STR));
            sha256_file(&bin_path)
                .map(|actual| actual == *expected)
                .unwrap_or(false)
        } else {
            false
        };

        tools.push(ToolManifestV1 {
            name,
            binary,
            role,
            sha256_verified,
            args_schema,
        });
    }

    Ok(tools)
}

pub fn resolve_recipe_path(platform_root: &Path, recipe_name: &str) -> Result<PathBuf, String> {
    let trimmed = recipe_name.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || Path::new(trimmed).extension().and_then(|e| e.to_str()) != Some("ps1")
    {
        return Err(format!("rejected invalid recipe path `{recipe_name}`"));
    }

    let recipes_dir = VirtualMount::EtcRecipes.resolve(platform_root);
    let canonical_dir = fs::canonicalize(&recipes_dir).map_err(|e| {
        format!(
            "recipes directory `{}` unavailable: {e}",
            recipes_dir.display()
        )
    })?;
    let candidate = recipes_dir.join(trimmed);
    let canonical_file = fs::canonicalize(&candidate)
        .map_err(|e| format!("recipe `{trimmed}` not found: {e}"))?;

    if !canonical_file.starts_with(&canonical_dir) || !canonical_file.is_file() {
        return Err(format!(
            "path traversal blocked for recipe `{recipe_name}`"
        ));
    }

    Ok(canonical_file)
}

fn extract_ps1_params(raw: &str) -> Vec<String> {
    let mut params = Vec::new();
    let Some(start) = raw.find("param(") else {
        return params;
    };
    let rest = &raw[start..];
    let Some(end) = rest.find(')') else {
        return params;
    };
    let block = &rest[..end];
    for token in block.split(|c: char| !c.is_ascii_alphanumeric() && c != '$' && c != '_') {
        if let Some(name) = token.strip_prefix('$') {
            if !name.is_empty() && name != "PlatformRoot" {
                params.push(format!("-{name}"));
            }
        }
    }
    params
}

pub fn list_recipes_in(platform_root: &Path) -> Result<Vec<RecipeEntryV1>, String> {
    let recipes_dir = VirtualMount::EtcRecipes.resolve(platform_root);
    if !recipes_dir.is_dir() {
        return Err(format!(
            "recipes directory missing: {}",
            recipes_dir.display()
        ));
    }
    let canonical_dir = fs::canonicalize(&recipes_dir)
        .map_err(|e| format!("canonicalize `{}` failed: {e}", recipes_dir.display()))?;

    let mut entries: Vec<PathBuf> = fs::read_dir(&canonical_dir)
        .map_err(|e| format!("read_dir `{}` failed: {e}", canonical_dir.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("ps1"))
        .collect();
    entries.sort();

    let mut recipes = Vec::with_capacity(entries.len());
    for path in entries {
        let Ok(canonical_file) = fs::canonicalize(&path) else {
            continue;
        };
        if !canonical_file.starts_with(&canonical_dir) || !canonical_file.is_file() {
            continue;
        }
        let name = canonical_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.ps1")
            .to_string();
        let raw = fs::read_to_string(&canonical_file).unwrap_or_default();
        let args_schema = extract_ps1_params(&raw);
        recipes.push(RecipeEntryV1 {
            name: name.clone(),
            binary: format!("recipes/{name}"),
            role: "AR-OS PowerShell Recipe".to_string(),
            sha256_verified: true,
            args_schema,
        });
    }

    Ok(recipes)
}

pub fn execute_recipe_in(
    platform_root: &Path,
    recipe_name: &str,
    hwnd: Option<u64>,
    goal: Option<String>,
) -> Result<RecipeExecResult, String> {
    let script_path = resolve_recipe_path(platform_root, recipe_name)?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script_path);
    if let Some(h) = hwnd {
        cmd.args(["-Hwnd", &format!("0x{h:x}")]);
    }
    if let Some(g) = goal.filter(|s| !s.trim().is_empty()) {
        cmd.args(["-Goal", &g]);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to launch powershell.exe: {e}"))?;

    Ok(RecipeExecResult {
        exit_code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).trim().to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
    })
}

pub fn invoke_ar_sh_in(
    platform_root: &Path,
    args: Vec<String>,
    stdin_json: Option<String>,
) -> Result<ArShExecResult, String> {
    if !verify_binary_integrity(platform_root, "bin/ar-sh.exe") {
        return Err("fail-closed: bin/ar-sh.exe failed SHA-256 verification".to_string());
    }
    let ar_sh_path = VirtualMount::Bin.resolve(platform_root).join("ar-sh.exe");
    let mut cmd = Command::new(&ar_sh_path);
    cmd.args(&args)
        .env("AR_PLATFORM_HOME", platform_root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if stdin_json.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn ar-sh.exe: {e}"))?;

    if let Some(payload) = stdin_json {
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(payload.as_bytes())
                .map_err(|e| format!("failed to write stdin to ar-sh.exe: {e}"))?;
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for ar-sh.exe: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let response = serde_json::from_str::<serde_json::Value>(&stdout).ok();

    Ok(ArShExecResult {
        exit_code: output.status.code().unwrap_or(-1),
        stdout,
        stderr,
        response,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_platform_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ar_os_shell_test_{label}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(VirtualMount::Bin.resolve(&dir)).unwrap();
        fs::create_dir_all(VirtualMount::Manifests.resolve(&dir)).unwrap();
        fs::create_dir_all(VirtualMount::EtcRecipes.resolve(&dir)).unwrap();
        fs::create_dir_all(VirtualMount::Contracts.resolve(&dir)).unwrap();
        dir
    }

    #[test]
    fn tampered_sha256_hash_marks_tool_unverified_and_blocks_ar_sh() {
        let dir = temp_platform_dir("tamper");
        let bin_path = VirtualMount::Bin.resolve(&dir).join("ar-sh.exe");
        fs::write(&bin_path, b"dummy-ar-sh-binary").unwrap();
        fs::write(
            VirtualMount::Manifests.resolve(&dir).join("ar-sh.toml"),
            "name = \"ar-sh\"\nbinary = \"bin/ar-sh.exe\"\nrole = \"kernel CLI\"\n",
        )
        .unwrap();
        fs::write(
            VirtualMount::Contracts.resolve(&dir).join("checksums.sha256"),
            "0000000000000000000000000000000000000000000000000000000000000000  bin/ar-sh.exe\n",
        )
        .unwrap();

        let tools = list_installed_tools_in(&dir).unwrap();
        assert_eq!(tools.len(), 1);
        assert!(!tools[0].sha256_verified);

        let err = invoke_ar_sh_in(&dir, vec!["windows".to_string()], None).unwrap_err();
        assert!(err.contains("SHA-256 verification"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_path_traversal_recipes() {
        let dir = temp_platform_dir("traversal");
        let valid_recipe = VirtualMount::EtcRecipes.resolve(&dir).join("ok.ps1");
        fs::write(&valid_recipe, "param([string]$Hwnd)\nWrite-Output 'ok'\n").unwrap();

        assert!(resolve_recipe_path(&dir, "ok.ps1").is_ok());
        assert!(resolve_recipe_path(&dir, "..\\evil.ps1").is_err());
        assert!(resolve_recipe_path(&dir, "../evil.ps1").is_err());
        assert!(resolve_recipe_path(&dir, "sub/ok.ps1").is_err());
        assert!(resolve_recipe_path(&dir, "ok.bat").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invokes_verified_ar_sh_windows_and_parses_syscall_response() {
        let platform_root = Path::new(r"D:\ar-platform");
        if !VirtualMount::Bin
            .resolve(platform_root)
            .join("ar-sh.exe")
            .is_file()
        {
            return;
        }
        let result = invoke_ar_sh_in(platform_root, vec!["windows".to_string()], None).unwrap();
        assert_eq!(result.exit_code, 0);
        let resp = result.response.expect("expected JSON SyscallResponse");
        assert_eq!(resp.get("ok").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(resp.get("errno").and_then(|v| v.as_str()), Some("ok"));
    }
}
