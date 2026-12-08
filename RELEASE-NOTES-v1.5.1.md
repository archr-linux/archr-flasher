# Arch R Flasher 1.5.1: Release Notes

> Duas falhas de gravação corrigidas, uma no Linux e uma no Windows.

## Correções

- **Linux: "Interactive authentication required" (#17).** O flasher pede ao sistema que não durma durante a gravação. Em alguns Linux esse pedido exige uma autenticação a mais, e a gravação inteira falhava antes de começar. Agora o flasher testa o pedido antes e, se ele for recusado, grava mesmo assim.
- **Windows: "Boot partition drive D:\ not accessible" (#26).** A imagem era gravada, mas a partição de boot às vezes ainda não estava pronta quando o flasher ia pôr o painel nela. Agora ele espera a partição, até 20 segundos.
