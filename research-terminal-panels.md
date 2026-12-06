# Pesquisa: terminais de painéis de servidores

## Conclusão aplicada ao ShadowPainel

Os painéis analisados convergem em um modelo: a saída do servidor é um fluxo de eventos separado do campo de comandos. O frontend mantém um tail inicial, atualiza em tempo real, permite busca/cópia/rolagem e mostra o estado da conexão. O campo de comando usa histórico próprio e não tenta transformar o visualizador de logs em um `cmd.exe` interativo.

Para o ShadowPainel, isso é especialmente importante no Terraria Windows. O processo nativo pode exigir uma console real do Windows, enquanto o painel precisa exibir logs e enviar comandos apenas quando o adaptador tiver stdin disponível. Por isso o console do painel deve ser ergonômico e orientado a linhas; a janela externa continua sendo usada somente quando o servidor realmente depende dela.

## Padrões encontrados

### Pterodactyl

O Panel usa xterm.js e WebSocket com o Wings. O terminal tem busca local, seleção/cópia, links, Unicode, ajuste visual ao tamanho da janela, histórico local de comandos e reconexão. A entrada do xterm fica desabilitada; comandos são enviados por um campo separado. O Wings captura stdin/stdout/stderr do contêiner, envia um tail inicial e aplica limites de entrada e throttling.

O Pterodactyl não é uma solução Windows nativa: a documentação do Wings declara suporte Linux e o fluxo depende de Docker/TTY. A arquitetura é útil para o ShadowPainel, mas o adaptador Windows precisa ser próprio.

Fontes: [API de console](https://docs.pterodactyl.io/v1/api/client-server/get-console-details), [Console.tsx](https://github.com/pterodactyl/panel/blob/1.0-develop/resources/scripts/components/server/console/Console.tsx), [WebSocket](https://github.com/pterodactyl/panel/blob/1.0-develop/resources/scripts/plugins/Websocket.ts), [Wings websocket](https://github.com/pterodactyl/wings/blob/develop/router/websocket/websocket.go).

### Pelican Panel

O Pelican mantém o mesmo modelo WebSocket + xterm. Acrescenta cópia integral, download do buffer, busca Ctrl+F, histórico por servidor, fila de ações durante reconexão, replay inicial e estados de erro. O Wings limita saída e valida comandos.

Resize comprovado é apenas visual no navegador. Não há evidência de resize remoto sem PTY. O console também não garante que um comando foi executado; normalmente garante apenas que foi escrito no stdin.

Fontes: [componente de console](https://github.com/pelican/panel/blob/main/resources/views/filament/components/server-console.blade.php), [widget de comandos](https://github.com/pelican/panel/blob/main/app/Filament/Server/Widgets/ServerConsole.php), [Wings](https://github.com/pelican/wings/blob/main/router/websocket/websocket.go), [configuração](https://github.com/pelican/wings/blob/main/config/config.go).

### Crafty Controller

O Crafty usa subprocesso com stdin em pipe, stdout capturado e stderr unido ao stdout. Mantém um buffer virtual limitado, transmite novas linhas por WebSocket e possui endpoint separado para snapshot de logs. A UI pausa o auto-scroll quando o usuário sobe a tela, oferece retorno ao fim e histórico local com setas.

No Windows, o Crafty documenta diferenças entre instalação Portable e Windows Service. O código também confirma que `terminate()` não equivale automaticamente a Ctrl+C; o painel precisa de política própria de parada graciosa e fallback.

Fontes: [server.py](https://gitlab.com/crafty-controller/crafty-4/-/blob/master/app/classes/shared/server.py), [logs API](https://gitlab.com/crafty-controller/crafty-4/-/blob/master/app/classes/web/routes/api/servers/server/logs.py), [terminal web](https://gitlab.com/crafty-controller/crafty-4/-/blob/master/app/frontend/templates/panel/server_term.html), [instalação Windows](https://docs.craftycontrol.com/pages/getting-started/installation/windows/).

### CubeCoders AMP

O AMP roda oficialmente no Windows e Linux, mas mostra uma limitação importante: alguns programas usam console falso ou não expõem stdout legível. Em certos casos, RCON ou arquivo de log é necessário. O console é enviado em tempo real ao navegador e pode desaparecer ao atualizar a página, pois o conteúdo fica em memória da sessão.

A lição é não classificar automaticamente “processo ativo sem saída capturável” como servidor offline. O ShadowPainel deve declarar a fonte da saída e informar quando está acompanhando somente uma janela externa, RCON ou arquivo.

Fontes: [AMP](https://cubecoders.com/AMP), [instalação](https://cubecoders.com/AMPInstall), [console ao atualizar](https://github.com/CubeCoders/AMP/issues/666), [console falso/RCON](https://github.com/CubeCoders/AMP/issues/668), [filtros solicitados](https://github.com/CubeCoders/AMP/issues/754).

### Terraria Dedicated Server GUI

A GUI dedicada de Terraria usa `RedirectStandardInput`, `RedirectStandardOutput` e `RedirectStandardError`, lê as linhas em threads e envia comandos com `WriteLine`. Ela oferece atalhos como `save`, `exit`, `exit-nosave` e `say`, mas usa um ListBox de tamanho fixo, sem busca, filtros, histórico persistente ou logging durável.

O ShadowPainel deve conservar a ideia de comandos rápidos, mas superar a GUI de referência com buffer estruturado, busca, filtros, exportação, timestamps, histórico e tratamento explícito de processo Windows.

Fontes: [Controller.cs](https://github.com/oiisamiio/TerrariaDedicatedServerGui/blob/master/cls/ServerClass/Controller.cs), [frmMain.cs](https://github.com/oiisamiio/TerrariaDedicatedServerGui/blob/master/frmMain.cs), [README](https://raw.githubusercontent.com/oiisamiio/TerrariaDedicatedServerGui/master/readme.md), [servidor Terraria](https://terraria.wiki.gg/wiki/Server).

## Implementação feita no console do ShadowPainel

A interface recebeu busca textual, filtros existentes por tipo de mensagem, contador de linhas, estado Ao vivo/Pausado, botão para ir ao fim, cópia das linhas visíveis, download em `.txt`, limpeza apenas da visualização e comandos rápidos específicos do Terraria. O histórico de comandos continua navegável com as setas e o Tab completa sugestões.

A limpeza é visual: não apaga os logs do servidor. Ao atualizar o estado, o painel recompõe a visualização. Isso evita perda de diagnóstico e segue o modelo snapshot + eventos observado nos painéis pesquisados.

## Próximos passos técnicos recomendados

1. Adicionar sequência/cursor aos eventos do backend para replay sem duplicação após reconexão.
2. Persistir logs por sessão com rotação e endpoint de exportação por intervalo.
3. Separar adaptadores stdout/stderr, RCON, arquivo e ConPTY/console Windows.
4. Mostrar “processo ativo, sem saída capturável” quando a janela externa for a única fonte.
5. Negociar capacidades como `supports_resize`, `supports_interactive_input`, `supports_rcon` e `supports_file_logs`.

A conclusão central é: um terminal ergonômico de painel não deve tentar substituir todas as consoles de jogos. Ele deve visualizar e operar o servidor de forma confiável, deixando o terminal real do Windows para os casos em que o processo exige uma console nativa.
