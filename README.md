<p align="center"><img src="docs/imagens/icone.png" width="104" alt="Ícone do IoT Ctr Hub"></p>

<h1 align="center">IoT Ctr Hub</h1>

<p align="center">
<b>Os aparelhos do Smart Life e do Tuya Smart no seu Windows, pela rede local.</b><br>
Liga/desliga, status ao vivo, alimentador de pet e cenas, numa janela pequena ou direto na bandeja.<br>
<sub>Gratuito e de código aberto, escrito em Rust. Em português. Sem anúncios e sem telemetria.</sub>
</p>

<p align="center">
<a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/Bacurovisk/iot-ctr-hub?label=vers%C3%A3o&color=2ea44f" alt="Versão mais recente"></a>
<a href="../../releases"><img src="https://img.shields.io/github/downloads/Bacurovisk/iot-ctr-hub/total?label=downloads&logo=github" alt="Total de downloads"></a>
<a href="../../actions/workflows/ci.yml"><img src="../../actions/workflows/ci.yml/badge.svg" alt="Situação do CI"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078d4" alt="Windows 10 e 11, 64 bits">
<img src="https://img.shields.io/badge/feito%20em-Rust-dea584?logo=rust" alt="Feito em Rust">
<a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-MIT-blue" alt="Licença MIT"></a>
</p>

<h3 align="center">
<a href="../../releases/latest">⬇ Baixar</a> &nbsp;·&nbsp;
<a href="#começar">📱 Conectar a conta</a> &nbsp;·&nbsp;
<a href="#problemas-comuns">🛠 Problemas comuns</a> &nbsp;·&nbsp;
<a href="../../issues/new/choose">💬 Problemas e ideias</a>
</h3>

<p align="center">
<picture>
<source media="(prefers-color-scheme: light)" srcset="docs/imagens/aparelhos-clara.png">
<img src="docs/imagens/aparelhos-escura.png" width="400" alt="Aba Dispositivos: luz ligada, tomada com corrente, potência e tensão, alimentador com bateria e próxima refeição, e ventilador desligado">
</picture>
<picture>
<source media="(prefers-color-scheme: light)" srcset="docs/imagens/cenas-clara.png">
<img src="docs/imagens/cenas-escura.png" width="400" alt="Aba Cenas: três cenas com o botão Executar e três automações, uma delas pausada">
</picture>
</p>

<details>
<summary><b>Mais imagens: configurações</b></summary>
<p align="center">
<img src="docs/imagens/configuracoes.png" width="400" alt="Configurações: iniciar com o Windows, mostrar os Detalhes nos cartões e procurar atualizações ao abrir">
</p>
</details>

> **English:** Windows tray app (Rust + Tauri) that controls Tuya Wi‑Fi devices (Smart Life / Tuya Smart)
> **over the local network**: on/off, live status, pet feeders and Smart Life scenes. Sign in once with a QR code
> to fetch the device keys. The app and the docs are in Portuguese.

## Conteúdo

| Comece aqui | Usando | Para desenvolvedores |
|---|---|---|
| [Baixar e instalar](#baixar-e-instalar) | [Recursos](#recursos) | [Pastas e comandos](#para-desenvolvedores) |
| [Começar](#começar) | [Problemas comuns](#problemas-comuns) | [Publicar uma versão](#publicar-uma-versão) |
| [Conta de desenvolvedor](#conta-de-desenvolvedor) | [Privacidade e segurança](#privacidade-e-segurança) | [Contribuir](#contribuir) |

## Baixar e instalar

Baixe o arquivo terminado em **`x64-setup.exe`** no [**lançamento mais recente**](../../releases/latest) e abra.
Funciona no Windows 10 e no 11, de 64 bits.

> [!NOTE]
> O instalador ainda **não tem assinatura digital do Windows**, então o SmartScreen pode mostrar "O Windows protegeu
> o computador". Clique em **Mais informações** e em **Executar assim mesmo**.

Quando sair uma versão nova, o app avisa ao abrir: clique em **Atualizar agora** e ele baixa, confere a assinatura do
projeto e se reinstala. O login e a lista de aparelhos continuam.

## Começar

1. No celular, abra o Smart Life ou o Tuya Smart e copie o **código de usuário**:
   **Eu > Configurações > Conta e segurança > Código de usuário**.
2. Abra o IoT Ctr Hub, cole o código e clique em **Gerar QR code**.
3. No celular, toque no leitor (canto superior direito da tela inicial), escaneie e confirme.

Pronto: os aparelhos da conta aparecem no PC. Aparelhos novos são pareados pelo app do celular e chegam ao PC sozinhos.

> [!IMPORTANT]
> **Só Smart Life e Tuya Smart funcionam.** Aparelhos em apps de marca própria precisam ser removidos de lá e pareados
> de novo no Smart Life.

<a id="conta-de-desenvolvedor"></a>
<details>
<summary><b>Conta de desenvolvedor: para automações, controle universal ou se o QR parar de funcionar</b></summary>

O login por QR usa o mesmo canal da integração da Tuya para o Home Assistant. A alternativa é um projeto gratuito em
[platform.tuya.com](https://platform.tuya.com):

1. No projeto, vincule a conta do app em **Devices > Link App Account**.
2. Em **Service API > Go to Authorize**, autorize **IoT Core**, **Smart Home Scene Linkage** (cenas) e
   **IR Control Hub Open Service** (controle universal).
3. No IoT Ctr Hub, abra **Conta > Conta de desenvolvedor** e informe o data center, o Access ID e o Access Secret.
   Marque **Lembrar neste PC** para o app buscar aparelhos novos sozinho e mostrar as cenas.

| | Login por QR | Conta de desenvolvedor |
|---|---|---|
| Aparelhos e chaves | Sim | Sim |
| Executar cenas | Sim | Sim |
| Ver, ativar e pausar automações | Não | Sim |
| Controle universal (IR) | Não | Sim |

</details>

## Recursos

<table>
<tr>
<td width="50%" valign="top"><b>⚡ Controle pela rede local</b><br>O liga/desliga vai direto do PC para o aparelho, e o status muda na hora, mesmo quando alguém usa o botão físico.</td>
<td width="50%" valign="top"><b>🔌 Consumo à vista</b><br>Tomadas com medição mostram corrente, potência e tensão no próprio cartão.</td>
</tr>
<tr>
<td valign="top"><b>🐾 Alimentador de pet</b><br>Sirva porções pelo PC e veja a última refeição, a próxima programada e a bateria.</td>
<td valign="top"><b>🎬 Cenas do Smart Life</b><br>Execute as cenas e ative ou pause as automações que você criou no celular.</td>
</tr>
<tr>
<td valign="top"><b>📺 Controle universal (IR)</b><br>Os controles cadastrados no celular e as teclas de cada um, inclusive as aprendidas.</td>
<td valign="top"><b>🖥 Sempre na bandeja</b><br>Feche a janela e o app continua perto do relógio, com liga/desliga no botão direito.</td>
</tr>
</table>

**Em detalhes:**

<details>
<summary><b>Aparelhos e status</b></summary>

- **Bolinha**: verde ligado (ou online, para aparelhos sem liga/desliga), cinza desligado, amarela reconectando (queda
  de menos de 30 segundos), vermelha offline.
- **Lista em dia**: a conta é conferida a cada 5 minutos, ou na hora pelo botão ⟳. O que for adicionado, renomeado ou
  removido no celular também muda no PC, sem reiniciar.
- **Organizar** muda a ordem dos cartões, arrastando ou pelas setas.
- **Detalhes** mostra o modelo, os dados que o aparelho envia e as últimas quedas de conexão.

</details>

<details>
<summary><b>Alimentador de pet</b></summary>

- **Servir**, com o número de porções. O cartão mostra **pronto** ou **servindo**.
- Numa queda longa, mostra **sem conexão** e há quanto tempo.
- Pilhas fracas, falta de ração e ração presa viram aviso quando a Tuya informa o significado do código de falha do
  modelo.

</details>

<details>
<summary><b>Cenas e automações</b></summary>

- Elas rodam na nuvem da Tuya, então não há conflito com o celular. Para criar ou editar, use o app do celular.
- Pelo login por QR a Tuya só mostra as cenas; as automações aparecem com a
  [conta de desenvolvedor](#conta-de-desenvolvedor).
- **Organizar** muda a ordem, que fica salva neste PC.

</details>

<details>
<summary><b>Controle universal (IR)</b></summary>

- **Mostrar controles** lista os controles cadastrados no celular. Para ar-condicionado, há ligar, desligar e
  temperatura.
- Precisa da [conta de desenvolvedor](#conta-de-desenvolvedor) e usa a nuvem da Tuya.

</details>

<details>
<summary><b>Janela, bandeja e configurações</b></summary>

- O ícone da bandeja fica azul quando algo está ligado. Clique para abrir a janela; com o botão direito, ligue e
  desligue aparelhos ou saia do app.
- Na engrenagem (⚙): iniciar com o Windows (abre direto na bandeja), mostrar ou esconder os **Detalhes**, limpar o
  histórico de quedas e procurar atualizações.
- O tema claro ou escuro segue o do Windows.

</details>

## Problemas comuns

<details>
<summary><b>O aparelho aparece offline</b></summary>

O PC precisa estar na mesma rede do aparelho. Fechar o app do celular às vezes ajuda. Em **Detalhes** aparecem as
últimas quedas, com hora, duração e erro. O histórico completo fica em
`%APPDATA%\io.github.bacurovisk.iotctrhub\quedas.json`, sem chaves nem senhas. Para recomeçar
do zero, use **Limpar histórico** na engrenagem (⚙).

</details>

<details>
<summary><b>Os aparelhos não são encontrados na rede</b></summary>

Libere o IoT Ctr Hub no Firewall do Windows (UDP 6666, 6667 e 7000).

</details>

<details>
<summary><b>As automações ou o controle universal não aparecem</b></summary>

Os dois precisam da [conta de desenvolvedor](#conta-de-desenvolvedor), com o Access Secret salvo e os serviços
autorizados no projeto da Tuya.

</details>

## Privacidade e segurança

- **Nada vai para o autor.** Não há telemetria nem anúncio. O app fala com os aparelhos na sua rede, com a nuvem da
  Tuya e com o GitHub, para procurar versões novas.
- **A nuvem da Tuya** é usada para o login, a lista e as chaves dos aparelhos, as cenas, o controle universal e, em
  alguns alimentadores, o histórico e a programação.
- **Os seus dados ficam no PC**, em `%APPDATA%\io.github.bacurovisk.iotctrhub\`, sem criptografia. O `devices.json`, o
  `conta-smartlife.json` e o `cloud.json` têm as chaves e o login: **não compartilhe**.
- **Falha de segurança?** Não abra uma issue: siga a [política de segurança](SECURITY.md).

## Para desenvolvedores

| Pasta | O que tem |
|---|---|
| [`crates/iotctr-core`](crates/iotctr-core) | Biblioteca: protocolo local Tuya 3.1 a 3.5 (via [`rustuya`](https://crates.io/crates/rustuya)), conexões contínuas, eventos, nuvem, cenas e IR, e as rotinas locais da linha de comando |
| [`crates/iotctr-cli`](crates/iotctr-cli) | A linha de comando `iotctr` |
| [`crates/iotctr-desktop`](crates/iotctr-desktop) | O app (Tauri 2, interface em HTML/JS puro) |

Precisa do [Rust](https://rustup.rs). Na pasta do projeto:

```
cargo run -p iotctr-desktop          # o app
cargo run -- --help                  # a linha de comando (scan, list, status, on, off, monitor...)
cargo test -p iotctr-core -p iotctr-cli
```

A linha de comando lê o `devices.json` da pasta atual (`-d` para outro caminho).

<a id="publicar-uma-versão"></a>
<details>
<summary><b>Publicar uma versão</b></summary>

O `release.yml` gera o instalador, a assinatura e o `latest.json` do atualizador, e cria um rascunho de release.
Atualize a versão em `Cargo.toml` e `crates/iotctr-desktop/tauri.conf.json`, então:

```
git tag v0.7.0
git push origin v0.7.0
```

Confira o rascunho em **Releases** e clique em **Publish release**: só então os apps instalados recebem a atualização.

A assinatura usa os Secrets `TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, criados com
`npx @tauri-apps/cli signer generate` (a chave pública fica em `tauri.conf.json`). Guarde a chave privada e a senha:
sem elas, os apps instalados não aceitam mais atualizações.

</details>

## Contribuir

Toda ajuda é bem-vinda: relatar um problema, sugerir, testar com outros aparelhos ou enviar código. Comece pelo
[guia de contribuição](CONTRIBUTING.md) e pelo [Código de Conduta](CODE_OF_CONDUCT.md). A situação da acessibilidade
está em [ACCESSIBILITY.md](ACCESSIBILITY.md).

## Licença

[MIT](LICENSE). Este projeto não é afiliado à Tuya nem a nenhum fabricante de aparelhos.
