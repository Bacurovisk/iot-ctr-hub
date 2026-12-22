## O que muda e por quê

<!-- Se resolve uma issue, escreva: Closes #123 -->

## Como foi testado

<!-- Versão do Windows e, se usou um aparelho de verdade, qual modelo. -->

## Conferência

- [ ] `cargo fmt --check` e `cargo clippy --workspace --all-targets -- -D warnings` passam
- [ ] `cargo test -p iotctr-core -p iotctr-cli` passa
- [ ] Não há chaves, tokens, IDs de aparelhos nem arquivos de configuração reais no código ou nos prints
- [ ] Se a interface mudou: funciona só com o teclado e nos temas claro e escuro (com print abaixo)
- [ ] README atualizado, se o uso mudou
