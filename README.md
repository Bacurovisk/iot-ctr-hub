# IoT Ctr Hub

[![CI](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml)

> **English:** Windows tray app (Rust + Tauri) that controls Tuya Wi‑Fi devices
> (Smart Life / Tuya Smart) **over the local network**: on/off, live status and schedules.
> Sign in once with a QR code to fetch the device keys. Docs below are in Portuguese.

App para Windows que controla aparelhos Wi‑Fi do **Smart Life** e do **Tuya Smart** pela
**rede local**: liga/desliga, status ao vivo, rotinas e ícone na bandeja. A nuvem só é usada
para buscar as chaves dos aparelhos.

## Instalar

Baixe o instalador em [Releases](https://github.com/Bacurovisk/iot-ctr-hub/releases)
(Windows 10 ou 11). O instalador não é assinado: se o SmartScreen avisar, clique em
**Mais informações > Executar assim mesmo**. O app se atualiza sozinho depois.

## Começar

1. No celular, abra o Smart Life ou o Tuya Smart e copie o **código de usuário**:
   **Eu > Configurações > Conta e segurança > Código de usuário**.
2. Abra o IoT Ctr Hub, cole o código e clique em **Gerar QR code**.
3. No celular, toque no leitor (canto superior direito da tela inicial), escaneie e confirme.

Pronto: os aparelhos da conta aparecem no PC. A lista é conferida a cada 10 minutos, então
aparelhos adicionados, renomeados ou removidos no celular também mudam no PC. Aparelhos novos
são pareados pelo app do celular.

- **Só Smart Life e Tuya Smart funcionam.** Aparelhos em apps de marca própria precisam ser
  removidos de lá e pareados de novo no Smart Life.
- O login usa o mesmo canal da integração da Tuya para o Home Assistant. Se um dia parar de
  funcionar, use **Conta > Conta de desenvolvedor** com um projeto gratuito em
  [platform.tuya.com](https://platform.tuya.com) (vincule a conta do app em
  **Devices > Link App Account** e use o Access ID e o Access Secret).

## Rotinas

Aba **Rotinas > Nova rotina**: num horário, no nascer ou pôr do sol (informe a localização no
fim da aba) ou desligar depois de X minutos ligado. Elas rodam enquanto o app estiver aberto,
mesmo minimizado na bandeja.

## Problemas comuns

- **Aparelho offline**: o PC precisa estar na mesma rede. Fechar o app do celular às vezes ajuda.
- **Nada aparece na busca**: libere o IoT Ctr Hub no Firewall do Windows (UDP 6666, 6667 e 7000).
- Os dados ficam em `%APPDATA%\io.github.bacurovisk.iotctrhub\`. O `devices.json` e o
  `conta-smartlife.json` têm as chaves e o login: não compartilhe.

## Para desenvolvedores

| pasta | o que é |
|-------|---------|
| `crates/iotctr-core` | biblioteca: protocolo local Tuya 3.1 a 3.5 (via [`rustuya`](https://crates.io/crates/rustuya)), conexões contínuas, eventos, rotinas e nuvem |
| `crates/iotctr-cli` | linha de comando `iotctr` |
| `crates/iotctr-desktop` | o app (Tauri 2, interface em HTML/JS puro) |

Precisa do [Rust](https://rustup.rs). Na pasta do projeto:

```
cargo run -p iotctr-desktop          # o app
cargo run -- --help                  # a linha de comando (scan, list, status, on, off, monitor...)
cargo test -p iotctr-core -p iotctr-cli
```

A linha de comando lê o `devices.json` da pasta atual (`-d` para outro caminho).

### Publicar uma versão

O `release.yml` gera o instalador, a assinatura e o `latest.json` do atualizador, e cria um
rascunho de release. Atualize a versão em `Cargo.toml` e `crates/iotctr-desktop/tauri.conf.json`,
então:

```
git tag v0.7.0
git push origin v0.7.0
```

Confira o rascunho em **Releases** e clique em **Publish release**: só então os apps instalados
recebem a atualização.

A assinatura usa os Secrets `TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`,
criados com `npx @tauri-apps/cli signer generate` (a chave pública fica em `tauri.conf.json`).
Guarde a chave privada e a senha: sem elas, os apps instalados não aceitam mais atualizações.

## Licença

MIT. Este projeto não é afiliado à Tuya nem a nenhum fabricante de aparelhos.
