# IoT Ctr Hub

[![CI](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/Bacurovisk/iot-ctr-hub/actions/workflows/ci.yml)

> **English:** IoT Ctr Hub is a Windows tray app (Rust + Tauri) that controls Tuya Wi‑Fi
> devices (Smart Life / Tuya Smart) **over the local network**: on/off, live status and
> schedules (time, sunrise/sunset, auto-off). Sign in once with a QR code from the Smart Life
> app to fetch the device keys. Also a Rust library and a CLI. Docs below are in Portuguese.

App para Windows que controla aparelhos Wi‑Fi da plataforma Tuya (os que funcionam no
**Smart Life** ou no **Tuya Smart**) **pela rede local**: liga/desliga, status ao vivo e
rotinas. A nuvem só é usada para buscar as chaves dos aparelhos, com login por QR code.
Fala o protocolo local Tuya (versões 3.1 a 3.5) usando a biblioteca
[`rustuya`](https://crates.io/crates/rustuya).

## Baixar

Pegue o instalador `.exe` mais recente em
[Releases](https://github.com/Bacurovisk/iot-ctr-hub/releases). Precisa do WebView2, que já
vem no Windows 10 e 11. O instalador não é assinado, então o Windows SmartScreen pode
avisar: clique em **Mais informações > Executar assim mesmo**.

## Para desenvolvedores

| pasta | o que é |
|-------|---------|
| `crates/iotctr-core` | biblioteca: lê o `devices.json`, mantém conexões contínuas, reconecta sozinha, guarda o status em cache e publica eventos em tempo real |
| `crates/iotctr-cli` | programa de linha de comando `iotctr` |
| `crates/iotctr-desktop` | app Windows (Tauri): login por QR, lista de aparelhos, liga/desliga, status ao vivo, rotinas e ícone na bandeja |

## 1. Instalar o Rust no Windows

1. Baixe e rode o `rustup-init.exe` em https://rustup.rs (ele pede para instalar o
   "Visual Studio Build Tools"; aceite).
2. Abra um novo terminal e confira: `cargo --version`.

## 2. Trazer seus aparelhos

Cada aparelho tem uma chave de 16 caracteres (local key) que só a nuvem Tuya conhece.
O app busca as chaves na sua conta e depois o controle é 100% local.

**Quais apps funcionam:** a Tuya só entrega as chaves de aparelhos que estão no
**Smart Life** ou no **Tuya Smart**. Apps de marca própria (de um fabricante específico) não podem ser
vinculados: o QR responde "Please use the designated APP". Para esses, remova o aparelho
do app da marca e pareie de novo pelo Smart Life (ele funciona igual, e você continua
usando o Smart Life no celular). Smart Life e Tuya Smart podem ser usados juntos.

### Jeito fácil: entrar com QR code (sem conta de desenvolvedor)

1. No celular, abra o Smart Life ou o Tuya Smart e copie o **código de usuário**:
   **Eu > Configurações** (engrenagem) **> Conta e segurança > Código de usuário**.
2. Abra o app no PC. Sem conta conectada, ele abre direto na tela **Entrar**
   (depois, a mesma tela fica em o botão **Conta**, no alto).
   Cole o código e clique em **Gerar QR code**.
3. No celular, toque no leitor (canto superior direito da tela inicial), escaneie o QR e
   confirme. O app lista os aparelhos da conta, grava o `devices.json` e abre a tela principal.

Depois disso o app confere a conta a cada 10 minutos: aparelhos adicionados, renomeados ou
removidos no celular aparecem (ou somem) no PC, com um aviso para reiniciar. Liga/desliga
feito no celular aparece na hora, pela rede local. Aparelhos novos são pareados pelo app do
celular (parear pelo PC não é possível: a Tuya só permite isso nos apps de celular).

O login fica em `%APPDATA%\io.github.bacurovisk.iotctrhub\conta-smartlife.json` (contém
tokens de acesso: não compartilhe). **Sair da conta** apaga esse arquivo e volta
para a tela de login.

> Este login usa o mesmo canal da integração oficial da Tuya para o Home Assistant. A Tuya
> não documenta esse canal para terceiros e pode mudar; se parar de funcionar, use a conta
> de desenvolvedor abaixo.

### Alternativa: conta de desenvolvedor Tuya

1. Crie uma conta gratuita em https://platform.tuya.com (Tuya IoT Platform).
2. Em **Cloud > Development > Create Cloud Project**: indústria "Smart Home",
   método "Smart Home", data center **Western America** (o usado no Brasil).
3. No projeto, **Devices > Link App Account > Add App Account**: escaneie o QR com o
   **Smart Life** e/ou o **Tuya Smart** (aba "Eu" > leitor no canto) e escolha
   "Automatic Link".
4. No app IoT Ctr Hub (PC): **Conta > Conta de desenvolvedor**.
   Informe o data center, o **Access ID** e o **Access Secret** (aba Overview do projeto)
   e clique em **Buscar aparelhos**.

Pela linha de comando: `cargo run -- nuvem --id <ACCESS_ID> --regiao us` (pede o Secret).
Ainda funciona usar um `devices.json` gerado pelo `python -m tinytuya wizard`.

> A local key muda se você remover e parear o aparelho de novo. Com o login por QR isso é
> atualizado sozinho; com a conta de desenvolvedor, clique em **Buscar aparelhos** de novo.
> Aparelhos que você colocou à mão no `devices.json` nunca são apagados.

## 3. Usar

Na pasta do projeto, com o `devices.json` nela (o PC precisa estar na mesma rede dos aparelhos):

```
cargo run -- scan                  # acha dispositivos Tuya na rede
cargo run -- list                  # lista o que está no devices.json
cargo run -- status                # status de todos
cargo run -- status chave          # status de um (mostra o nome de cada DP)
cargo run -- on chave              # liga
cargo run -- off chave             # desliga
cargo run -- toggle chave          # inverte
cargo run -- set chave countdown_1 60   # define um DP pelo código ou número
cargo run -- monitor               # tudo em tempo real (Ctrl-C para sair)
cargo run -- rotinas               # lista as rotinas e a próxima execução
cargo run -- executar "noite"      # executa uma rotina agora
cargo run -- rodar                 # fica rodando e executa as rotinas na hora (sem o app)
cargo run -- nuvem --id <ID>       # busca aparelhos e chaves na nuvem Tuya
```

O nome pode ser só parte do nome ou o id. O liga/desliga principal é achado pelo
mapeamento do `devices.json` (`switch_1`, `switch_led`...), então lâmpadas e tomadas
funcionam sem precisar informar o DP. Para um executável único:
`cargo build --release` gera `target\release\iotctr.exe`.

## 4. App Windows

```
cargo run -p iotctr-desktop
```

O app procura o `devices.json` nesta ordem: variável `IOTCTR_DEVICES`, pasta atual, pasta do
executável e `%APPDATA%\io.github.bacurovisk.iotctrhub\`. Se não achar, mostra onde colocar.

- Cada aparelho aparece como um cartão com chave de liga/desliga e status ao vivo
  (inclusive quando alguém aperta o botão físico ou usa o app no celular).
- Em "Detalhes" aparecem todos os DPs com o nome de cada um.
- Fechar a janela só esconde: o app continua no ícone da bandeja (perto do relógio).
  Clique no ícone para abrir; clique com o botão direito para ligar/desligar direto
  ou sair. O ícone fica azul quando algo está ligado.

Precisa do WebView2, que já vem no Windows 10 e 11.

Para gerar um instalador (`.exe`):

```
cargo install tauri-cli --version "^2" --locked
cd crates\iotctr-desktop
cargo tauri build
```

O instalador fica em `target\release\bundle\nsis\`. Como o app tem atualização
automática, o build do instalador precisa da chave de assinatura nas variáveis
`TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (veja abaixo).

### Atualizações automáticas

O app procura versão nova no GitHub Releases ao abrir (dá para desligar em **Conta**) e,
se houver, mostra **Atualizar agora**: baixa o instalador, confere a assinatura e reinstala
mantendo login, aparelhos e rotinas. Usa o
[updater oficial do Tauri](https://v2.tauri.app/plugin/updater/).

Configuração (uma vez só, no PC de quem publica):

1. Gere o par de chaves:
   ```
   npx @tauri-apps/cli signer generate -w "$env:USERPROFILE\.tauri\iot-ctr-hub.key"
   ```
   Escolha uma senha. Guarde o arquivo `.key` e a senha num lugar seguro: **sem eles, quem já
   instalou não recebe mais atualizações** e precisa baixar a próxima versão à mão.
2. Copie o conteúdo de `iot-ctr-hub.key.pub` para `plugins.updater.pubkey` em
   `crates/iotctr-desktop/tauri.conf.json` (no lugar de `COLE_AQUI_A_CHAVE_PUBLICA`) e faça commit.
3. No GitHub: **Settings > Secrets and variables > Actions > New repository secret**:
   `TAURI_SIGNING_PRIVATE_KEY` com o conteúdo do arquivo `.key`, e
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` com a senha.

### Publicar uma versão

O workflow `release.yml` gera o instalador no GitHub Actions e cria um rascunho de release.
Atualize a versão em `Cargo.toml` e em `crates/iotctr-desktop/tauri.conf.json`, depois:

```
git tag v0.6.0
git push origin v0.6.0
```

Quando terminar, abra **Releases**, confira o rascunho e clique em **Publish release**.

## 5. Rotinas

No app, aba **Rotinas** > **Nova rotina**. Três tipos:

- **Num horário**: ex.: desligar tudo às 23:00, só em dias úteis.
- **No nascer ou pôr do sol**: com minutos antes/depois. Precisa da latitude e longitude
  da sua casa (campo "Localização" no fim da aba).
- **Quando ficar ligado por um tempo**: desliga sozinho depois de X minutos ligado.

As rotinas rodam enquanto o app (ou `iotctr rodar`) estiver aberto, inclusive minimizado na
bandeja. Ficam salvas em `routines.json`, ao lado do `devices.json`; veja o formato em
[`routines.exemplo.json`](routines.exemplo.json). Se o PC estava desligado ou dormindo na
hora, a rotina é pulada (não roda atrasada mais de 10 minutos).

## Usando a biblioteca

```rust
use iotctr_core::{Hub, HubEvent};

let hub = Hub::from_file("devices.json")?;
hub.wait_ready(std::time::Duration::from_secs(10)).await;
hub.turn_on("chave").await?;

let mut eventos = hub.subscribe();
while let Ok(ev) = eventos.recv().await {
    if let HubEvent::Changed { name, changes, .. } = ev {
        println!("{name}: {changes:?}");
    }
}
```

## Testes e contribuição

`cargo test -p iotctr-core -p iotctr-cli` roda os testes, incluindo um teste de ponta a ponta contra
um aparelho Tuya simulado (não precisa de aparelho real). O CI no GitHub roda `cargo fmt`,
`clippy` e os testes no Linux e no Windows a cada push e pull request. Contribuições são
bem-vindas: abra uma issue ou um PR.

Este projeto não é afiliado à Tuya nem a nenhum fabricante de aparelhos.

## Problemas comuns

- **"está desconectado"**: key errada, versão do protocolo errada, ou o app no celular
  conectado ao aparelho naquele momento. Feche o app e tente.
- **`scan` não acha nada**: o Firewall do Windows pode bloquear UDP nas portas 6666, 6667
  e 7000. Libere o `iotctr.exe` e o `IoT Ctr Hub` quando o Windows perguntar.
- Para ver detalhes: `$env:RUST_LOG="rustuya_tokio=debug"` no PowerShell antes de rodar.

`devices.json`, `tuya-raw.json` e `snapshot.json` contêm as chaves dos seus aparelhos:
não publique (já estão no `.gitignore`, assim como o seu `routines.json`).

## Licença

MIT
