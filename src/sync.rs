use crate::manifest::{normalize_rel_key, should_preserve, validate_relative_path, Manifest, ManifestFile};
use anyhow::{anyhow, bail, Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const WORKER_THREADS: usize = 6;
const MAX_DOWNLOAD_ATTEMPTS: usize = 3;

#[derive(Debug, Default, Clone, Copy)]
pub struct SyncStats {
    pub baixados: usize,
    pub atualizados: usize,
    pub preservados: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FmlPatchResult {
    Created,
    Updated,
    AlreadyDisabled,
}

pub fn build_http_client() -> Result<Client> {
    Client::builder()
        .user_agent("Aesyl-TLauncher-Installer/1.0")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180))
        .build()
        .context("Falha ao inicializar cliente HTTP")
}

pub fn fetch_manifest_with_retry(client: &Client, url: &str) -> Result<Manifest> {
    let mut last_err = None;

    for attempt in 1..=MAX_DOWNLOAD_ATTEMPTS {
        match client.get(url).send() {
            Ok(resp) => {
                if resp.status().is_success() {
                    let body = resp
                        .text()
                        .context("Falha ao ler o corpo do manifest.json")?;
                    return crate::manifest::parse_manifest(&body);
                } else {
                    last_err = Some(anyhow!("Servidor retornou status HTTP {}", resp.status()));
                }
            }
            Err(err) => {
                last_err = Some(anyhow!(err));
            }
        }

        if attempt < MAX_DOWNLOAD_ATTEMPTS {
            let backoff = Duration::from_secs(attempt as u64 * 2);
            eprintln!(
                "  Aviso: tentativa {attempt}/{MAX_DOWNLOAD_ATTEMPTS} de baixar o manifest falhou. Tentando novamente em {}s...",
                backoff.as_secs()
            );
            std::thread::sleep(backoff);
        }
    }

    Err(last_err
        .unwrap_or_else(|| anyhow!("Erro desconhecido ao baixar manifest.json"))
        .context("Não foi possível baixar o manifest.json da última release do Aesyl"))
}

pub fn compute_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)
        .with_context(|| format!("Falha ao abrir arquivo para SHA-256: {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn download_file_once(client: &Client, url: &str, dest: &Path, expected_sha256: &str) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Falha ao criar pasta {}", parent.display()))?;
    }

    let tmp_name = format!(
        "{}.aesyl.tmp",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download")
    );
    let tmp_path = dest.with_file_name(tmp_name);

    let result = (|| -> Result<()> {
        let mut resp = client
            .get(url)
            .send()
            .with_context(|| format!("Erro de rede ao baixar {url}"))?;

        if !resp.status().is_success() {
            bail!("HTTP {} ao baixar {}", resp.status(), url);
        }

        let mut out = File::create(&tmp_path)
            .with_context(|| format!("Falha ao criar arquivo temporário {}", tmp_path.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65536];

        loop {
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
        }
        out.flush()?;
        drop(out);

        let actual_sha = hex_lower(&hasher.finalize());
        if !actual_sha.eq_ignore_ascii_case(expected_sha256.trim()) {
            bail!(
                "SHA-256 inválido para {} (esperado {}, obtido {})",
                dest.display(),
                expected_sha256,
                actual_sha
            );
        }

        if let Err(rename_err) = fs::rename(&tmp_path, dest) {
            if dest.exists() {
                let _ = fs::remove_file(dest);
                fs::rename(&tmp_path, dest).with_context(|| {
                    format!(
                        "Falha ao mover arquivo baixado para {} ({})",
                        dest.display(),
                        rename_err
                    )
                })?;
            } else {
                return Err(rename_err).with_context(|| {
                    format!("Falha ao mover arquivo baixado para {}", dest.display())
                });
            }
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    result
}

fn download_file_with_retry(
    client: &Client,
    file: &ManifestFile,
    dest: &Path,
) -> Result<()> {
    let mut last_err = None;
    for attempt in 1..=MAX_DOWNLOAD_ATTEMPTS {
        match download_file_once(client, &file.url, dest, &file.sha256) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt < MAX_DOWNLOAD_ATTEMPTS {
                    std::thread::sleep(Duration::from_secs(attempt as u64));
                }
            }
        }
    }
    Err(last_err
        .unwrap_or_else(|| anyhow!("Erro desconhecido no download"))
        .context(format!("Falha ao baixar '{}' após {MAX_DOWNLOAD_ATTEMPTS} tentativas", file.path)))
}

pub fn sync_manifest_files(
    client: &Client,
    version_dir: &Path,
    manifest: &Manifest,
) -> Result<SyncStats> {
    // Validate all paths upfront so we never touch unsafe paths.
    let mut tasks: VecDeque<(ManifestFile, std::path::PathBuf)> =
        VecDeque::with_capacity(manifest.arquivos.len());
    for file in &manifest.arquivos {
        let rel = validate_relative_path(&file.path)?;
        tasks.push_back((file.clone(), version_dir.join(rel)));
    }

    let total = tasks.len() as u64;
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::with_template(
            "[{elapsed_precise}] [{bar:38.cyan/blue}] {pos}/{len} arquivos ({percent}%) {msg}",
        )
        .unwrap_or_else(|_| ProgressStyle::default_bar())
        .progress_chars("=> "),
    );
    pb.set_message("Sincronizando...");

    let queue = Mutex::new(tasks);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let baixados = AtomicUsize::new(0);
    let atualizados = AtomicUsize::new(0);
    let preservados = AtomicUsize::new(0);

    let worker_count = WORKER_THREADS.min(manifest.arquivos.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| loop {
                let next_item = {
                    let mut guard = queue.lock().unwrap();
                    guard.pop_front()
                };

                let Some((file, dest)) = next_item else {
                    break;
                };

                if should_preserve(&file.path, &manifest.preservar) && dest.exists() {
                    preservados.fetch_add(1, Ordering::Relaxed);
                    pb.inc(1);
                    continue;
                }

                let already_valid = match fs::metadata(&dest) {
                    Ok(meta) if meta.is_file() && meta.len() == file.size => {
                        match compute_sha256(&dest) {
                            Ok(hash) => hash.eq_ignore_ascii_case(file.sha256.trim()),
                            Err(_) => false,
                        }
                    }
                    _ => false,
                };

                if already_valid {
                    atualizados.fetch_add(1, Ordering::Relaxed);
                    pb.inc(1);
                    continue;
                }

                let short_name = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&file.path);
                pb.set_message(format!("Baixando {short_name}"));

                match download_file_with_retry(client, &file, &dest) {
                    Ok(()) => {
                        baixados.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(err) => {
                        let mut err_guard = errors.lock().unwrap();
                        err_guard.push(format!("{:#}", err));
                    }
                }
                pb.inc(1);
            });
        }
    });

    pb.finish_with_message("Sincronização concluída!");

    let errs = errors.into_inner().unwrap();
    if !errs.is_empty() {
        let preview = errs.iter().take(5).cloned().collect::<Vec<_>>().join("\n  - ");
        bail!(
            "{} arquivo(s) falharam durante o download:\n  - {}",
            errs.len(),
            preview
        );
    }

    Ok(SyncStats {
        baixados: baixados.load(Ordering::Relaxed),
        atualizados: atualizados.load(Ordering::Relaxed),
        preservados: preservados.load(Ordering::Relaxed),
    })
}

fn is_tlauncher_skin_cape(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|name| name.to_lowercase().starts_with("tl_skin_cape"))
        .unwrap_or(false)
}

fn cleanup_dir_recursive(
    base_dir: &Path,
    current_dir: &Path,
    is_root_managed: bool,
    expected_keys: &HashSet<String>,
    preserve_patterns: &[String],
    removed: &mut usize,
) -> Result<()> {
    let entries = match fs::read_dir(current_dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(err).with_context(|| {
                format!("Falha ao ler pasta gerenciada {}", current_dir.display())
            })
        }
    };

    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            cleanup_dir_recursive(
                base_dir,
                &path,
                false,
                expected_keys,
                preserve_patterns,
                removed,
            )?;
            continue;
        }

        if is_tlauncher_skin_cape(&path) {
            continue;
        }

        let rel = path
            .strip_prefix(base_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        let rel_key = normalize_rel_key(&rel);

        if should_preserve(&rel, preserve_patterns) {
            continue;
        }

        if !expected_keys.contains(&rel_key) {
            fs::remove_file(&path)
                .with_context(|| format!("Falha ao remover arquivo antigo {}", path.display()))?;
            *removed += 1;
        }
    }

    if !is_root_managed {
        if let Ok(mut rd) = fs::read_dir(current_dir) {
            if rd.next().is_none() {
                let _ = fs::remove_dir(current_dir);
            }
        }
    }

    Ok(())
}

/// Removes files in managed folders (`mods`, `resourcepacks`, `shaderpacks`) that are not listed
/// in `manifest.arquivos`, while always preserving `tl_skin_cape*` files injected by TLauncher.
pub fn cleanup_managed_folders(
    version_dir: &Path,
    managed_folders: &[String],
    expected_files: &[ManifestFile],
    preserve_patterns: &[String],
) -> Result<usize> {
    let expected_keys: HashSet<String> = expected_files
        .iter()
        .map(|f| normalize_rel_key(&f.path))
        .collect();

    let mut removed = 0usize;
    for folder in managed_folders {
        let safe_rel = validate_relative_path(folder)?;
        let folder_path = version_dir.join(safe_rel);
        if !folder_path.exists() {
            continue;
        }
        cleanup_dir_recursive(
            version_dir,
            &folder_path,
            true,
            &expected_keys,
            preserve_patterns,
            &mut removed,
        )?;
    }

    Ok(removed)
}

/// Ensures `earlyWindowControl = false` is set in `config/fml.toml` for Forge 47.4.28 compatibility
/// with TLauncher.
pub fn patch_fml_toml(fml_path: &Path) -> Result<FmlPatchResult> {
    if let Some(parent) = fml_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Falha ao criar pasta {}", parent.display()))?;
    }

    if !fml_path.exists() {
        let content = "# Configuração gerada automaticamente pelo Instalador Aesyl para compatibilidade com TLauncher\nearlyWindowControl = false\n";
        fs::write(fml_path, content)
            .with_context(|| format!("Falha ao criar {}", fml_path.display()))?;
        return Ok(FmlPatchResult::Created);
    }

    let original = fs::read_to_string(fml_path)
        .with_context(|| format!("Falha ao ler {}", fml_path.display()))?;
    let line_ending = if original.contains("\r\n") { "\r\n" } else { "\n" };

    let mut found = false;
    let mut changed = false;
    let mut lines: Vec<String> = Vec::new();

    for line in original.lines() {
        let trimmed = line.trim();
        let is_key = !trimmed.starts_with('#')
            && trimmed
                .strip_prefix("earlyWindowControl")
                .map(|rest| {
                    let r = rest.trim_start();
                    r.starts_with('=')
                })
                .unwrap_or(false);

        if is_key {
            found = true;
            if trimmed != "earlyWindowControl = false" {
                lines.push("earlyWindowControl = false".to_string());
                changed = true;
            } else {
                lines.push(line.to_string());
            }
        } else {
            lines.push(line.to_string());
        }
    }

    if !found {
        lines.push("earlyWindowControl = false".to_string());
        changed = true;
    }

    if !changed {
        return Ok(FmlPatchResult::AlreadyDisabled);
    }

    let mut updated = lines.join(line_ending);
    updated.push_str(line_ending);

    fs::write(fml_path, updated)
        .with_context(|| format!("Falha ao gravar {}", fml_path.display()))?;
    Ok(FmlPatchResult::Updated)
}
