# Acessibilidade

> **English:** What works today, known barriers and how to report one. This page comes from
> reading the interface code; the app has not been tested with screen readers yet.

Queremos que qualquer pessoa consiga controlar os próprios aparelhos pelo IoT Ctr Hub. Esta página
diz o que já funciona e o que ainda falta. Ela foi escrita a partir do código da interface na
versão 0.6.3: **ainda não houve teste com leitores de tela**, nem avaliação formal de conformidade
com as WCAG.

## Onde o app roda

Windows 10 e 11, com a interface em português. A interface é uma página web exibida pelo WebView2
da Microsoft. A linha de comando `iotctr` também controla os aparelhos, em texto.

## O que já existe

- Os controles são botões, caixas e campos nativos, que recebem o foco do teclado.
- A ordem da lista pode ser mudada pelos botões ▲ e ▼, sem arrastar.
- O estado do aparelho aparece em texto (ligado, desligado, reconectando, offline), não só na cor
  da bolinha.
- Os botões só com ícone e os interruptores têm nome para leitores de tela.
- O tema claro ou escuro segue o do Windows.

## Barreiras conhecidas

- As abas **Dispositivos** e **Cenas** não respondem às setas do teclado: use Tab e Enter.
- Os avisos no rodapé somem depois de 4 segundos.
- A lista de aparelhos é anunciada a cada mudança, o que pode ser repetitivo com leitor de tela.
- Os botões **Servir**, **Executar**, ▲ e ▼ não dizem a qual aparelho ou cena pertencem.
- Cartões de aparelhos offline e o interruptor desligado têm contraste baixo.
- Nomes e informações longas são cortados na linha do cartão.
- As animações não seguem a opção do Windows de reduzir movimento.
- O login por QR code exige escanear a tela com o celular. A alternativa é **Conta de
  desenvolvedor**, que usa só campos de texto, mas é mais trabalhosa de configurar.

## Encontrou uma barreira?

Abra uma [issue de acessibilidade](https://github.com/Bacurovisk/iot-ctr-hub/issues/new?template=acessibilidade.yml)
em português ou inglês, dizendo o que tentou fazer e qual tecnologia assistiva usa, se usar.
O projeto é mantido no tempo livre, sem prazo garantido.

## Para quem contribui

Mudanças na interface devem funcionar só com o teclado, dar nome a todo controle e não depender
apenas de cor. Se a mudança resolver ou criar uma barreira, atualize esta página no mesmo pull
request.
