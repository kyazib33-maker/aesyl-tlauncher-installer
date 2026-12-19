mod manifest;
mod sync;
mod win32;

use anyhow::{Context, Result};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const APP_TITLE: &str = "Aesyl — Instalador Oficial para TLauncher";
const AESYL_PROFILE_JSON: &str = include_str!("../assets/Aesyl.json");
const TLAUNCHER_ADDITIONAL_JSON: &str = include_str!("../assets/TLauncherAdditional.json");

fn locate_minecraft_dir() -> Result<PathBuf> {
    let appdata = env::var_os("APPDATA")
        .context("Variável de ambiente %APPDATA% não encontrada neste sistema.")?;
    Ok(PathBuf::from(appdata).join(".minecraft"))
}

fn write_if_changed(path: &Path, content: &str) -> Result<bool> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    fs::write(path, content)
        .with_context(|| format!("Falha ao gravar arquivo de perfil {}", path.display()))?;
    Ok(true)
}

fn run_installer() -> Result<()> {
    let started = Instant::now();

    win32::set_console_title(APP_TITLE);
    println!("============================================================");
    println!("        Aesyl — Instalador Oficial para TLauncher");
    println!("============================================================");
    println!();

    // 1. Locate %APPDATA%\.minecraft and prepare versions\Aesyl
    let mc_dir = locate_minecraft_dir()?;
    if !mc_dir.exists() {
        println!(
            "Aviso: a pasta '{}' não foi encontrada.",
            mc_dir.display()
        );
        println!("       Certifique-se de que o TLauncher está instalado neste computador.");
        println!("       A pasta do perfil Aesyl será criada automaticamente mesmo assim.");
        println!();
    } else {
        println!("[1/5] Pasta do Minecraft encontrada: {}", mc_dir.display());
    }

    let version_dir = mc_dir.join("versions").join("Aesyl");
    fs::create_dir_all(&version_dir).with_context(|| {
        format!(
            "Não foi possível criar a pasta da versão Aesyl em {}",
            version_dir.display()
        )
    })?;

    // 2. Write embedded TLauncher profile files
    println!("[2/5] Configurando perfil isolado do TLauncher (Forge 47.4.28)...");
    write_if_changed(&version_dir.join("Aesyl.json"), AESYL_PROFILE_JSON)?;
    write_if_changed(
        &version_dir.join("TLauncherAdditional.json"),
        TLAUNCHER_ADDITIONAL_JSON,
    )?;

    // 3. Download latest manifest.json
    println!("[3/5] Buscando última versão do modpack Aesyl no GitHub...");
    let client = sync::build_http_client()?;
    let manifest = sync::fetch_manifest_with_retry(&client, manifest::MANIFEST_URL)?;
    let pack_name = manifest.pack.as_deref().unwrap_or("Aesyl");
    println!(
        "      Pacote {} v{} — {} arquivos",
        pack_name,
        manifest.versao,
        manifest.arquivos.len()
    );
    println!();

    // 4. Sync files in parallel (SHA-256) + clean managed folders
    println!("[4/5] Sincronizando arquivos (verificação SHA-256)...");
    let stats = sync::sync_manifest_files(&client, &version_dir, &manifest)?;

    let managed = if manifest.pastas_gerenciadas.is_empty() {
        manifest::default_managed_folders()
    } else {
        manifest.pastas_gerenciadas.clone()
    };

    let removidos = sync::cleanup_managed_folders(
        &version_dir,
        &managed,
        &manifest.arquivos,
        &manifest.preservar,
    )?;

    // 5. Apply Forge 47.4.28 / TLauncher earlyWindowControl fix
    println!("[5/5] Aplicando correção automática do TLauncher (config/fml.toml)...");
    let fml_path = version_dir.join("config").join("fml.toml");
    let fml_result = sync::patch_fml_toml(&fml_path)?;
    let fml_status = match fml_result {
        sync::FmlPatchResult::Created => "criado com earlyWindowControl = false",
        sync::FmlPatchResult::Updated => "atualizado para earlyWindowControl = false",
        sync::FmlPatchResult::AlreadyDisabled => "já configurado corretamente",
    };

    let elapsed = started.elapsed();

    println!();
    println!("============================================================");
    println!("  Aesyl v{} instalado com sucesso!", manifest.versao);
    println!("============================================================");
    println!("  Pasta instalada : {}", version_dir.display());
    println!("  Baixados        : {}", stats.baixados);
    println!("  Já atualizados  : {}", stats.atualizados);
    if stats.preservados > 0 {
        println!("  Preservados     : {}", stats.preservados);
    }
    println!("  Removidos       : {}", removidos);
    println!("  fml.toml        : {}", fml_status);
    println!("  Tempo total     : {:.1}s", elapsed.as_secs_f64());
    println!("============================================================");
    println!();

    let msg = format!(
        "Aesyl v{} instalado com sucesso!\n\nAgora abra o TLauncher, selecione a versão 'Aesyl' e clique em Entrar no Jogo.",
        manifest.versao
    );
    win32::show_info_box(APP_TITLE, &msg);

    Ok(())
}

fn pause_before_exit() {
    print!("\nPressione Enter para fechar...");
    let _ = io::stdout().flush();
    let mut dummy = String::new();
    let _ = io::stdin().read_line(&mut dummy);
}

fn main() {
    if let Err(err) = run_installer() {
        eprintln!();
        eprintln!("============================================================");
        eprintln!("  ERRO AO INSTALAR O AESYL");
        eprintln!("============================================================");
        eprintln!("{err:#}");
        eprintln!();
        eprintln!("Verifique sua conexão com a internet e tente novamente.");

        let dialog_msg = format!(
            "Ocorreu um erro durante a instalação do Aesyl:\n\n{err:#}\n\nVerifique sua conexão com a internet e tente novamente."
        );
        win32::show_error_box("Erro — Instalador Aesyl", &dialog_msg);
        pause_before_exit();
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{parse_manifest, should_preserve, validate_relative_path, ManifestFile};
    use crate::sync::{cleanup_managed_folders, patch_fml_toml, FmlPatchResult};
    use tempfile::tempdir;

    #[test]
    fn test_parse_manifest() {
        let sample = r#"{
            "esquema": 1,
            "pack": "Aesyl",
            "versao": "0.1.200",
            "pastas_gerenciadas": ["mods", "resourcepacks", "shaderpacks"],
            "preservar": ["saves", "options.txt", "config/*-client-local.*"],
            "arquivos": [
                {
                    "path": "mods/aesylengine-0.1.104.jar",
                    "sha256": "abcdef0123456789",
                    "size": 12345,
                    "url": "https://example.com/mods__aesylengine-0.1.104.jar"
                }
            ]
        }"#;

        let parsed = parse_manifest(sample).expect("manifest válido deve ser parseado");
        assert_eq!(parsed.versao, "0.1.200");
        assert_eq!(parsed.pack.as_deref(), Some("Aesyl"));
        assert_eq!(parsed.pastas_gerenciadas.len(), 3);
        assert_eq!(parsed.arquivos.len(), 1);
        assert_eq!(parsed.arquivos[0].path, "mods/aesylengine-0.1.104.jar");
        assert_eq!(parsed.arquivos[0].size, 12345);
        assert!(should_preserve("options.txt", &parsed.preservar));
        assert!(should_preserve("saves/meu_mundo/level.dat", &parsed.preservar));
        assert!(should_preserve("config/foo-client-local.toml", &parsed.preservar));
        assert!(!should_preserve("mods/aesylengine-0.1.104.jar", &parsed.preservar));
    }

    #[test]
    fn test_path_traversal_protection() {
        assert!(validate_relative_path("../evil.jar").is_err());
        assert!(validate_relative_path("mods/../../Windows/system32/evil.dll").is_err());
        assert!(validate_relative_path(r"mods\..\evil.jar").is_err());
        assert!(validate_relative_path("/etc/passwd").is_err());
        assert!(validate_relative_path(r"\Windows\win.ini").is_err());
        assert!(validate_relative_path(r"C:\Users\evil.jar").is_err());
        assert!(validate_relative_path("").is_err());

        let ok = validate_relative_path("mods/aesylmenu-0.4.21.jar").expect("caminho válido");
        assert_eq!(ok, PathBuf::from("mods").join("aesylmenu-0.4.21.jar"));
    }

    #[test]
    fn test_patch_fml_toml_cases() {
        let dir = tempdir().unwrap();

        // 1. Arquivo inexistente -> cria com earlyWindowControl = false
        let fml_missing = dir.path().join("missing").join("fml.toml");
        let res = patch_fml_toml(&fml_missing).unwrap();
        assert_eq!(res, FmlPatchResult::Created);
        let content = fs::read_to_string(&fml_missing).unwrap();
        assert!(content.contains("earlyWindowControl = false"));

        // 2. Arquivo com earlyWindowControl = true -> atualiza para false
        let fml_true = dir.path().join("true_fml.toml");
        fs::write(
            &fml_true,
            "# FML config\nmaxThreads = -1\nearlyWindowControl = true\nversionCheck = true\n",
        )
        .unwrap();
        let res = patch_fml_toml(&fml_true).unwrap();
        assert_eq!(res, FmlPatchResult::Updated);
        let content = fs::read_to_string(&fml_true).unwrap();
        assert!(content.contains("earlyWindowControl = false"));
        assert!(!content.contains("earlyWindowControl = true"));
        assert!(content.contains("maxThreads = -1"));
        assert!(content.contains("versionCheck = true"));

        // 3. Re-aplicar quando já está false -> AlreadyDisabled
        let res_again = patch_fml_toml(&fml_true).unwrap();
        assert_eq!(res_again, FmlPatchResult::AlreadyDisabled);

        // 4. Arquivo sem a chave -> adiciona earlyWindowControl = false
        let fml_no_key = dir.path().join("no_key_fml.toml");
        fs::write(&fml_no_key, "versionCheck = true\n").unwrap();
        let res = patch_fml_toml(&fml_no_key).unwrap();
        assert_eq!(res, FmlPatchResult::Updated);
        let content = fs::read_to_string(&fml_no_key).unwrap();
        assert!(content.contains("versionCheck = true"));
        assert!(content.contains("earlyWindowControl = false"));
    }

    #[test]
    fn test_cleanup_preserves_tl_skin_cape() {
        let dir = tempdir().unwrap();
        let mods_dir = dir.path().join("mods");
        fs::create_dir_all(&mods_dir).unwrap();

        let keep_mod = mods_dir.join("aesylengine-0.1.104.jar");
        let old_mod = mods_dir.join("aesylengine-0.1.99.jar");
        let tl_cape = mods_dir.join("tl_skin_cape_forge_1.20_1.20.1-1.32.jar");
        let tl_cape_upper = mods_dir.join("TL_SKIN_CAPE_extra.jar");

        fs::write(&keep_mod, b"ok").unwrap();
        fs::write(&old_mod, b"old").unwrap();
        fs::write(&tl_cape, b"cape").unwrap();
        fs::write(&tl_cape_upper, b"cape2").unwrap();

        let expected = vec![ManifestFile {
            path: "mods/aesylengine-0.1.104.jar".to_string(),
            sha256: "00".to_string(),
            size: 2,
            url: "https://example.com/a.jar".to_string(),
        }];

        let removed = cleanup_managed_folders(
            dir.path(),
            &["mods".to_string(), "resourcepacks".to_string(), "shaderpacks".to_string()],
            &expected,
            &["options.txt".to_string()],
        )
        .unwrap();

        assert_eq!(removed, 1);
        assert!(keep_mod.exists(), "mod esperado deve ser mantido");
        assert!(!old_mod.exists(), "mod antigo deve ser removido");
        assert!(tl_cape.exists(), "tl_skin_cape deve ser preservado");
        assert!(
            tl_cape_upper.exists(),
            "tl_skin_cape em maiúsculas deve ser preservado"
        );
    }

    #[test]
    fn test_embedded_assets_are_valid_json_without_personal_data() {
        for (name, raw) in [
            ("Aesyl.json", AESYL_PROFILE_JSON),
            ("TLauncherAdditional.json", TLAUNCHER_ADDITIONAL_JSON),
        ] {
            let parsed: serde_json::Value =
                serde_json::from_str(raw).unwrap_or_else(|e| panic!("{name} inválido: {e}"));
            assert!(parsed.is_object());
            assert!(
                !raw.to_lowercase().contains("benic"),
                "{name} não pode conter dados pessoais"
            );
            assert!(
                !raw.contains(r"C:\"),
                "{name} não pode conter caminhos absolutos"
            );
        }

        let tl: serde_json::Value = serde_json::from_str(TLAUNCHER_ADDITIONAL_JSON).unwrap();
        assert_eq!(tl["modpack"]["name"], "Aesyl");
        assert_eq!(tl["modpack"]["memory"], 6832);
        assert_eq!(tl["modpack"]["version"]["minecraftVersionName"]["name"], "47.4.28");
        assert_eq!(tl["modpack"]["version"]["mods"].as_array().unwrap().len(), 0);
        assert_eq!(
            tl["modpack"]["version"]["resourcePacks"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }
}
