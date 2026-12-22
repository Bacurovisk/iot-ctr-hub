# Como contribuir

> **English:** Issues and pull requests are welcome in Portuguese or English.
> Please remove device keys, tokens and IDs from anything you post.

Obrigado pelo interesse! Relatos de problemas, ideias, testes com aparelhos diferentes e código
são bem-vindos. Ao participar, siga o [Código de Conduta](CODE_OF_CONDUCT.md).

## Antes de publicar qualquer coisa

O `devices.json`, o `conta-smartlife.json` e o `cloud.json` têm as chaves dos aparelhos e o login
da conta. **Nunca** os anexe a uma issue ou a um pull request. Em prints e textos, esconda também
o ID do aparelho, o código de usuário, o QR code, o Access ID e o Access Secret.

Achou uma falha de segurança? Não abra uma issue: veja a [política de segurança](SECURITY.md).

## Relatar um problema ou sugerir algo

Procure antes nas [issues](https://github.com/Bacurovisk/iot-ctr-hub/issues?q=is%3Aissue) e em
**Problemas comuns** no [README](README.md). Se não achar, abra uma
[issue nova](https://github.com/Bacurovisk/iot-ctr-hub/issues/new/choose) com o formulário que
combina com o caso.

Para um aparelho que aparece mas não tem os controles certos, ajuda muito informar a categoria e
os códigos (DPs) que aparecem em **Detalhes** no cartão dele.

## Enviar código

Para mudanças grandes, abra uma issue primeiro para combinar a ideia.

1. Faça um fork e crie um branch a partir de `main`.
2. Instale o [Rust](https://rustup.rs) (a versão mínima está em `Cargo.toml`). Para compilar o
   app no Windows, instale também as ferramentas de C++ da Microsoft, como nos
   [pré-requisitos do Tauri](https://v2.tauri.app/start/prerequisites/). Não precisa de Node.
3. Faça a mudança. A organização das pastas está em **Para desenvolvedores** no
   [README](README.md).
4. Rode as mesmas verificações do CI:

   ```
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test -p iotctr-core -p iotctr-cli
   ```

5. Abra o pull request para `main` e preencha o modelo.

Os testes usam aparelhos e nuvem simulados, então não é preciso ter um aparelho Tuya para
rodá-los. Se você testou com um aparelho de verdade, diga qual no pull request.

### Convenções

- Textos da interface, comentários e documentação em português.
- A interface é HTML, CSS e JavaScript puros, sem framework nem etapa de build.
- Mudou o protocolo ou a nuvem? Inclua um teste em `crates/iotctr-core/tests`.
- Mudou a interface? Confira se ela funciona só com o teclado e nos temas claro e escuro. Veja
  [ACCESSIBILITY.md](ACCESSIBILITY.md).
- Não mude o número da versão: isso é feito na hora de publicar.

## Licença

Ao contribuir, você concorda que a sua contribuição seja distribuída sob a [licença MIT](LICENSE)
do projeto.
