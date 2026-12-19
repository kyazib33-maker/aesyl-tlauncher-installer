use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Component, PathBuf};

pub const MANIFEST_URL: &str =
    "https://github.com/kyazib33-maker/aesyl-pack/releases/latest/download/manifest.json";

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub versao: String,
    #[serde(default)]
    pub pack: Option<String>,
    #[serde(default = "default_managed_folders")]
    pub pastas_gerenciadas: Vec<String>,
    #[serde(default)]
    pub preservar: Vec<String>,
    #[serde(default)]
    pub arquivos: Vec<ManifestFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub url: String,
}

pub fn default_managed_folders() -> Vec<String> {
    vec![
        "mods".to_string(),
        "resourcepacks".to_string(),
        "shaderpacks".to_string(),
    ]
}

pub fn parse_manifest(raw: &str) -> Result<Manifest> {
    let manifest: Manifest =
        serde_json::from_str(raw).context("Falha ao interpretar o manifest.json do pacote Aesyl")?;
    if manifest.versao.trim().is_empty() {
        bail!("O manifest.json não contém uma versão válida.");
    }
    Ok(manifest)
}

/// Validates that a manifest path is strictly relative and safe against path traversal.
pub fn validate_relative_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Caminho vazio encontrado no manifest.json");
    }
    if trimmed.contains('\0') {
        bail!("Caminho inválido (caractere nulo): {raw}");
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        bail!("Caminho absoluto não permitido no manifest.json: {raw}");
    }

    // Normalize backslashes to forward slashes before inspecting components so traversal is caught
    // consistently across platforms.
    let normalized = trimmed.replace('\\', "/");
    let mut clean = PathBuf::new();

    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            bail!("Caminho com traversal ('..') não permitido: {raw}");
        }
        if segment.contains(':') {
            bail!("Prefixo de unidade não permitido no manifest.json: {raw}");
        }
        clean.push(segment);
    }

    if clean.as_os_str().is_empty() {
        bail!("Caminho relativo inválido no manifest.json: {raw}");
    }

    // Double-check via std::path::Path components.
    for comp in clean.components() {
        match comp {
            Component::Normal(_) => {}
            _ => bail!("Componente de caminho não permitido: {raw}"),
        }
    }

    Ok(clean)
}

/// Normalizes a relative path to lowercase forward-slash form for matching.
pub fn normalize_rel_key(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches("./")
        .trim_matches('/')
        .to_lowercase()
}

/// Simple wildcard matcher supporting `*` (matches any sequence of characters).
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
}

pub fn should_preserve(rel_path: &str, preserve_patterns: &[String]) -> bool {
    let rel = normalize_rel_key(rel_path);
    for raw_pat in preserve_patterns {
        let pat = normalize_rel_key(raw_pat);
        if pat.is_empty() {
            continue;
        }
        if pat.contains('*') {
            if glob_match(&pat, &rel) {
                return true;
            }
        } else if rel == pat || rel.starts_with(&format!("{pat}/")) {
            return true;
        }
    }
    false
}
