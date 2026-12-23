# IoT Ctr Hub

[![CI](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml)

> **English:** Windows tray app (Rust + Tauri) that controls Tuya Wi‑Fi devices
> (Smart Life / Tuya Smart) **over the local network**: on/off, live status, pet feeders and Smart Life scenes.
> Sign in once with a QR code to fetch the device keys. Docs below are in Portuguese.

App para Windows que controla aparelhos Wi‑Fi do **Smart Life** e do **Tuya Smart** pela
**rede local**: liga/desliga, status ao vivo, alimentador de pet e ícone na bandeja. A nuvem só
é usada para buscar as chaves dos aparelhos e para as cenas do Smart Life.

## Instalar

Baixe o instalador em [Releases](https://github.com/Bacurovisk/iot-ctr-hub/releases)
(Windows 10 ou 11). O instalador não é assinado: se o SmartScreen avisar, clique em
**Mais informações > Executar assim mesmo**. O app se atualiza sozinho depois.

## Começar

1. No celular, abra o Smart Life ou o Tuya Smart e copie o **código de usuário**:
   **Eu > Configurações > Conta e segurança > Código de usuário**.
2. Abra o IoT Ctr Hub, cole o código e clique em **Gerar QR code**.
3. No celular, toque no leitor (canto superior direito da tela inicial), escaneie e confirme.

Pronto: os aparelhos da conta aparecem no PC. A lista é conferida a cada 5 minutos (ou na hora
pelo botão ⟳), então aparelhos adicionados, renomeados ou removidos no celular também mudam no
PC, sem reiniciar. Aparelhos novos são pareados pelo app do celular. Para mudar a ordem da
lista, use **Organizar** e arraste os cartões (ou use as setas). Na engrenagem (⚙) ficam as
configurações: iniciar com o Windows (abre direto na bandeja), mostrar ou esconder os
**Detalhes** dos cartões e as atualizações.

- **Bolinha**: verde ligado (ou online, para aparelhos sem liga/desliga), cinza desligado,
  amarela reconectando (queda de menos de 30 segundos), vermelha offline. Tomadas com medição mostram corrente, potência e tensão ao lado.

- **Alimentador de pet**: o cartão tem **Servir** (com o número de porções) e mostra a última
  refeição, a próxima programada e a bateria. Aparelhos sem liga/desliga não mostram o botão.
  Conectado, ele aparece como **pronto** ou **servindo**; numa queda longa, como **sem conexão**
  e há quanto tempo. Pilhas fracas, falta de ração e ração presa viram aviso quando a Tuya informa
  o significado do código de falha do modelo.
- **Controle universal (IR)**: **Mostrar controles** lista os controles cadastrados no celular
  e as teclas de cada um, inclusive as aprendidas. Precisa da conta de desenvolvedor (abaixo)
  com o serviço **IR Control Hub Open Service** autorizado.

- **Só Smart Life e Tuya Smart funcionam.** Aparelhos em apps de marca própria precisam ser
  removidos de lá e pareados de novo no Smart Life.
- O login usa o mesmo canal da integração da Tuya para o Home Assistant. Se um dia parar de
  funcionar, use **Conta > Conta de desenvolvedor** com um projeto gratuito em
  [platform.tuya.com](https://platform.tuya.com) (vincule a conta do app em
  **Devices > Link App Account** e use o Access ID e o Access Secret). Marque **Lembrar neste
  PC** para o app buscar aparelhos novos sozinho e mostrar as cenas. Serviços que o projeto
  precisa ter autorizados (**Service API > Go to Authorize**): **IoT Core**, **Smart Home Scene
  Linkage** (cenas) e **IR Control Hub Open Service** (controle universal).

## Cenas

A aba **Cenas** mostra as cenas e automações criadas no app do celular: dá para executar uma
cena e ativar ou pausar uma automação. Elas rodam na nuvem da Tuya, então não há conflito com o
celular. Pelo login por QR a Tuya só mostra as cenas; as automações aparecem com a conta de
desenvolvedor. Use **Organizar** para mudar a ordem (fica salva neste PC).

## Problemas comuns

- **Aparelho offline**: o PC precisa estar na mesma rede. Fechar o app do celular às vezes ajuda.
  Em Detalhes aparecem as últimas quedas, com hora, duração e erro. O histórico completo fica em
  `%APPDATA%\io.github.bacurovisk.iotctrhub\quedas.json` (sem chaves nem senhas).
- **Nada aparece na busca**: libere o IoT Ctr Hub no Firewall do Windows (UDP 6666, 6667 e 7000).
- Os dados ficam em `%APPDATA%\io.github.bacurovisk.iotctrhub\`. O `devices.json` e o
  `conta-smartlife.json` têm as chaves e o login (e o `cloud.json`, o Access Secret se você
  pediu para lembrar): não compartilhe.

## Para desenvolvedores

| pasta | o que é |
|-------|---------|
| `crates/iotctr-core` | biblioteca: protocolo local Tuya 3.1 a 3.5 (via [`rustuya`](https://crates.io/crates/rustuya)), conexões contínuas, eventos, nuvem, cenas e IR (e as rotinas locais usadas pela linha de comando) |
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
