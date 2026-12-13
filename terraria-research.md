# Referências da correção Terraria

- https://terraria.wiki.gg/wiki/Server
  - O servidor Windows usa TerrariaServer.exe e serverconfig.txt.
  - Parâmetros documentados incluem -config, -world, -port, -players/-maxplayers, -pass/-password, -motd, -autocreate, -worldname, -banlist, -secure, -noupnp, -seed, entre outros.
  - Arquivos Windows normalmente ficam juntos: TerrariaServer.exe, serverconfig.txt, start-server.bat.
  - A criação assistida pode usar -autocreate, -worldname, -world, -seed e -difficulty conforme suporte da versão.

- https://playit.gg/support/terraria-dedicated-server-windows/
  - Guia testado com Terraria 1.4.5.8.
  - Recomenda manter TerrariaServer.exe, serverconfig.txt e start-server.bat na mesma pasta.
  - Exemplo de serverconfig.txt usa world, autocreate, worldname, difficulty, maxplayers, port, upnp e motd.
  - Comandos de console documentados incluem save e exit.
  - XNA Framework 4.0 pode ser necessário no Windows quando o servidor não inicia.

- https://www.microsoft.com/en-us/download/details.aspx?id=20914
  - Instalador oficial Microsoft XNA Framework Redistributable 4.0:
    https://download.microsoft.com/download/a/c/2/ac2c903b-e6e8-42c2-9fd7-bebac362a930/xnafx40_redist.msi

- https://forums.terraria.org/index.php?threads/relogic-native-dll.58469/
  - Relatos técnicos indicam que ReLogic.Native.dll faz parte do conjunto necessário no Windows.

Diagnóstico do projeto:
- O commit a01288d / v0.11.8 é o último commit de main.
- O backend já possui portable-pty e ProcessInput, mas atualmente há caminhos distintos: Terraria vanilla passa por console externo/pipe em partes do código e tModLoader usa ConPTY.
- A função prepare_terraria_server_config atual escolhe automaticamente o primeiro mundo e não recebe configurações personalizadas do usuário.
- A tela atual de Mundos é voltada para Minecraft e usa level_type/seed de Minecraft; Terraria precisa de um fluxo próprio.
- Minecraft deve continuar usando o fluxo atual sem ConPTY.
