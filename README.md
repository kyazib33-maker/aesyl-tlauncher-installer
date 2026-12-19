# Aesyl — Instalador Oficial para TLauncher

Instalador executável nativo para Windows (em Rust) que baixa, atualiza e configura automaticamente o modpack **Aesyl** para jogadores de **TLauncher**.

## Download

Baixe a versão mais recente diretamente pelo link abaixo:

- **[Baixar Aesyl-Instalador-TLauncher.exe](https://github.com/kyazib33-maker/aesyl-tlauncher-installer/releases/latest/download/Aesyl-Instalador-TLauncher.exe)**

> A verificação de integridade (`SHA256SUMS.txt`) está disponível na página da [última release](https://github.com/kyazib33-maker/aesyl-tlauncher-installer/releases/latest).

## Como usar (passo a passo)

1. **Feche o TLauncher** caso ele esteja aberto.
2. Dê **dois cliques** no arquivo `Aesyl-Instalador-TLauncher.exe`.
3. **Aguarde** a sincronização dos arquivos concluir (na primeira vez pode levar alguns minutos; nas próximas atualizações, o instalador baixa apenas o que mudou).
4. **Abra o TLauncher**, selecione a versão **`Aesyl`** na lista de versões e clique em **Entrar no Jogo**.

> Sempre que houver uma atualização do modpack, basta executar o mesmo `Aesyl-Instalador-TLauncher.exe` novamente.

## O que ele faz automaticamente

1. Localiza `%APPDATA%\.minecraft` e cria/atualiza o perfil isolado `versions\Aesyl` (`Aesyl.json` e `TLauncherAdditional.json` já embutidos no `.exe`).
2. Baixa o `manifest.json` da última release (`latest`) de `kyazib33-maker/aesyl-pack`.
3. Sincroniza todos os arquivos em paralelo (6 threads) com verificação de integridade **SHA-256**, pulando arquivos já atualizados.
4. Remove mods/packs obsoletos apenas nas pastas gerenciadas (`mods`, `resourcepacks`, `shaderpacks`), preservando sempre arquivos `tl_skin_cape*` injetados pelo TLauncher.
5. Aplica automaticamente `earlyWindowControl = false` em `versions\Aesyl\config\fml.toml` para compatibilidade do Forge `47.4.28` no TLauncher.

## Transparência e Segurança

- **Código 100% aberto em Rust:** todo o código-fonte deste instalador está público neste repositório para qualquer pessoa inspecionar e compilar.
- **Fonte oficial com verificação SHA-256:** o instalador baixa apenas os arquivos oficiais do modpack publicados no repositório público [`kyazib33-maker/aesyl-pack`](https://github.com/kyazib33-maker/aesyl-pack), validando o hash **SHA-256** de cada arquivo antes de gravar no disco.
- **Privacidade:** não coleta, não armazena e não envia nenhum dado do usuário (telemetria zero).
- **Preserva seus dados pessoais:** não apaga nem sobrescreve `options.txt`, `saves`, `screenshots`, `servers.dat`, `logs` ou configurações locais do jogador.

## Compilação (para desenvolvedores)

```powershell
cargo test
cargo build --release
```

O executável final será gerado em `target\release\aesyl-tlauncher-installer.exe`.
