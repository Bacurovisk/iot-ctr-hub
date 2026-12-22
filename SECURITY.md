# Política de segurança

> **English:** Please report vulnerabilities privately through
> [GitHub's private reporting form](https://github.com/Bacurovisk/iot-ctr-hub/security/advisories/new),
> not in a public issue. Only the latest release gets fixes.

## Versões com suporte

Só a [versão mais recente](https://github.com/Bacurovisk/iot-ctr-hub/releases/latest) recebe
correções. O app se atualiza sozinho, então atualize antes de relatar.

## Como relatar uma falha

**Não abra uma issue pública.** Use o
[relato privado do GitHub](https://github.com/Bacurovisk/iot-ctr-hub/security/advisories/new)
(aba **Security** do repositório). Só quem mantém o projeto vê o relato.

Inclua, se puder:

- a versão do app e do Windows;
- o que alguém conseguiria fazer com a falha;
- os passos para reproduzir.

Não mande chaves, tokens nem arquivos de configuração reais: troque os valores por exemplos.

Este é um projeto pessoal, mantido no tempo livre, sem prazo garantido de resposta. A conversa e
a correção acontecem no próprio relato, e a falha é divulgada depois que a versão corrigida sair.

## O que já é conhecido

- **As chaves ficam em texto puro no PC.** `devices.json`, `conta-smartlife.json` e `cloud.json`,
  em `%APPDATA%\io.github.bacurovisk.iotctrhub\`, não são criptografados. Quem tem acesso à sua
  conta do Windows consegue lê-los. O Access Secret só é salvo se **Lembrar neste PC** estiver
  marcado.
- **O instalador não tem assinatura do Windows**, por isso o aviso do SmartScreen. Baixe só pelas
  [Releases](https://github.com/Bacurovisk/iot-ctr-hub/releases). As atualizações automáticas são
  assinadas com a chave do projeto e conferidas pelo app antes de instalar.

Falhas nos aparelhos, no Smart Life, no Tuya Smart ou na nuvem da Tuya devem ser relatadas à Tuya
ou ao fabricante.

## Se as suas chaves vazaram

- **Chave de um aparelho:** remova o aparelho no app do celular e pareie de novo, o que gera uma
  chave nova.
- **Access Secret:** gere outro no seu projeto em [platform.tuya.com](https://platform.tuya.com).
- **Login por QR:** use **Conta > Sair da conta** no IoT Ctr Hub e entre de novo.
