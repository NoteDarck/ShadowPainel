<script lang="ts">
  import { afterUpdate, onMount } from 'svelte';

  const APP_VERSION = '0.11.15';

  // ── Tipos ──
  type Log = { time:string; text:string; kind:string };
  type Version = { id:string; kind:string; release_time:string };
  type TerrariaVersion = { id:string; code:string; kind:string };
  type ServerTypeOption = { id:string; name:string; description:string; icon_url:string };
  type ContentItem = {
    filename:string; size:number; kind:string; title?:string;
    project_id?:string; version_number?:string; icon_url?:string;
    installed_version?:string; source?:'modrinth'|'curseforge';
  };
  type ContentResult = {
    project_id:string; title:string; description:string;
    icon_url?:string; downloads:number; version_number?:string; installed?:boolean;
    author?:string; source?:'modrinth'|'curseforge'; game_versions?:string[]; url?:string;
  };
  type ModVersion = {
    id: string;
    version_number: string;
    game_versions: string[];
    loaders: string[];
    date_published: string;
    filename?:string;
    source?:'modrinth'|'curseforge';
    downloads?:number;
  };
  type BackupItem = { name:string; size:number; created:string };
  type HealthLevel = 'ok' | 'warn' | 'danger';
  type HealthItem = { id:string; label:string; level:HealthLevel; detail:string };
  type HealthView = { level:HealthLevel; items:HealthItem[]; advice:string[] };
  type NetworkCheck = { id:string; label:string; level:HealthLevel; detail:string };
  type NetworkDiagnostic = {
    port:number; local_ip:string|null; public_ip:string|null; checks:NetworkCheck[];
    summary:string; recommendation:string;
  };
  type WhitelistEntry = { uuid:string; name:string };
  type WhitelistView = { entries:WhitelistEntry[]; enabled:boolean; online_mode:boolean };
  type UpdateInfo = {
    current_version:string; latest_version:string; available:boolean; release_url:string;
    notes:string; published_at:string; asset_name:string|null; asset_size:number; can_rollback:boolean;
  };
  type CurseForgeStatus = { mode:string; configured:boolean; ok:boolean; message:string };
  type ShadowTunnel = { name:string; status:string; public_tcp_address:string; public_udp_address:string; local_destination:string; local_type:string };
  type PlayitStatus = { installed:boolean; running:boolean; executable?:string; pid?:number|null; message:string; docs_url:string };
  type E4allConfig = {
    minecraft_dir:string;
    use_broker:boolean; broker_url:string; relay_host:string; relay_port:number;
    restore_dedicated_commands:boolean; use_whitelist:boolean; host_enabled:boolean;
    prevent_pause_while_hosting:boolean;
    dialtone_host_enabled:boolean; dialtone_player_enabled:boolean;
    dialtone_relay_map:string; dialtone_sanitize_ticket:boolean;
    reconnect_max_attempts:number; reconnect_base_delay_seconds:number;
    keepalive_interval_seconds:number; login_ready_timeout_ms:number;
    relay_connect_timeout_ms:number;
    offline_mode:boolean; hide_domain_in_chat:boolean; voice_p2p_enabled:boolean; use_e4all:boolean;
  };
  type E4allStatus = {
    dir_exists:boolean; config_exists:boolean; config_path:string;
    level:string; message:string;
  };
  type E4allLinkView = {
    link:string|null; source:string|null; active:boolean;
    checked_at:string; qr_svg:string|null;
  };
  type LauncherCandidate = {
    label: string; path: string; exists: boolean; config_exists: boolean;
  };
  type ServerProperties = {
    motd:string; max_players:number; gamemode:string; difficulty:string;
    white_list:boolean; online_mode:boolean; allow_flight:boolean; force_gamemode:boolean;
    spawn_protection:number; require_resource_pack:boolean; resource_pack:string;
    resource_pack_prompt:string; view_distance:number; simulation_distance:number;
    pvp:boolean; spawn_monsters:boolean; spawn_animals:boolean; generate_structures:boolean;
    hardcore:boolean; enable_command_block:boolean; allow_nether:boolean;
    level_name:string; level_seed:string; level_type:string; server_port:number;
    icon_exists:boolean; timezone:string; java_version:string;
  };
  type Server = {
    status:string; address:string; players:number; memory_mb:number;
    memory_limit_gb:number; cpu_percent:number; uptime_seconds:number; server_size_bytes:number;
    server_name:string; version:string; loader:string; base_loader:string; kind:string; server_dir:string; java_path:string;
    java_detected:boolean; installed:boolean; eula_accepted:boolean; installing:boolean; transferring:boolean;
    curseforge_mode:string; curseforge_configured:boolean;
    e4all:E4allConfig; e4all_link:string|null; logs:Log[];
    java_major:number|null; required_java_major:number; java_managed:boolean;
    auto_backup:boolean; health:HealthView; external_console:boolean;
  };
  type ServerSummary = { server_name:string; version:string; kind:string; server_dir:string; installed:boolean; active:boolean; status:string; server_size_bytes:number };
  type SetupConfig = { server_name:string; server_dir:string; memory_limit_gb:number; loader:string; base_loader:string; kind:string };
  type WorldSummary = { name:string; path:string; active:boolean; size_bytes:number; has_level_dat:boolean; universe_configured:boolean; dimensions:string[] };
  type ServerFileEntry = { name:string; path:string; directory:boolean; size:number; modified?:string };
  type ContentUpdate = { key:string; project_id:string; kind:string; filename:string; title?:string; source:'modrinth'|'curseforge'; current_version:string; latest_version:string; version_id:string; dependency?:boolean };
  type TerrariaSteamInfo = {
    terraria_installed:boolean; tmodloader_installed:boolean;
    terraria_path:string|null; tmodloader_path:string|null;
    terraria_version:string|null; tmodloader_version:string|null;
    workshop_url:string;
  };
  type TerrariaWorkshopItem = { id:string; title:string; description:string; preview_url?:string; url:string };
  type TerrariaWorldConfig = {
    name:string; size:'small'|'medium'|'large'; difficulty:'classic'|'expert'|'master'|'journey';
    seed:string; world_path:string; max_players:number; port:number; password:string; motd:string;
    upnp:boolean; secure:boolean;
  };
  type TerrariaWorld = { name:string; path:string; filename?:string; size_bytes?:number; active?:boolean; status?:string };

  type MetricPoint = { time:string; cpu:number; memory:number; players:number };

  const E4_DEFAULTS: Omit<E4allConfig, 'minecraft_dir'> = {
    use_broker:true, broker_url:'https://broker.e4mc.link/getBestRelay', relay_host:'test.e4mc.link', relay_port:25575,
    restore_dedicated_commands:true, use_whitelist:false, host_enabled:true, prevent_pause_while_hosting:true,
    dialtone_host_enabled:true, dialtone_player_enabled:true, dialtone_relay_map:'https://natives.e4mc.link/relaymap.json', dialtone_sanitize_ticket:true,
    reconnect_max_attempts:5, reconnect_base_delay_seconds:2, keepalive_interval_seconds:15,
    login_ready_timeout_ms:15000, relay_connect_timeout_ms:15000, offline_mode:false, hide_domain_in_chat:false, voice_p2p_enabled:true, use_e4all:true,
  };

  let server:Server = {
    status:'offline', address:'localhost:25565', players:0, memory_mb:0,
    memory_limit_gb:4, cpu_percent:0, uptime_seconds:0,
     server_name:'Meu servidor', version:'', loader:'vanilla', base_loader:'', kind:'manual',

    server_dir:'~/Minecraft/MeuServidor', java_path:'java',
    java_detected:false, installed:false, eula_accepted:false, installing:false, transferring:false,
    curseforge_mode:'proxy', curseforge_configured:false,
    e4all:{ minecraft_dir:'~/.minecraft', ...E4_DEFAULTS }, e4all_link:null,
    java_major:null, required_java_major:21, java_managed:false,
    auto_backup:true,
    health:{ level:'ok', items:[], advice:[] },
    server_size_bytes:0,
    logs:[], external_console:false
  };
  let versions:Version[] = [];
  let serverTypes:ServerTypeOption[] = [
    ['vanilla','Vanilla','Servidor oficial do Minecraft'], ['paper','Paper','Plugins e alto desempenho'],
    ['pufferfish','Pufferfish','Paper otimizado para desempenho'], ['spigot','Spigot','Servidor Bukkit/Spigot'],
    ['folia','Folia','Paper para regiões independentes'], ['purpur','Purpur','Paper com configurações avançadas'],
    ['waterfall','Waterfall','Proxy compatível com BungeeCord'], ['velocity','Velocity','Proxy moderno para redes'],
    ['fabric','Fabric','Loader leve para mods'], ['bungeecord','BungeeCord','Proxy clássico para redes'],
    ['quilt','Quilt','Loader compatível com mods Fabric'], ['forge','Forge','Loader tradicional para mods'],
    ['neoforge','NeoForge','Loader moderno para mods'], ['mohist','Mohist','Forge com suporte a plugins'],
    ['arclight','Arclight','Forge/Fabric com suporte a plugins'], ['sponge','Sponge','API para mods e plugins'],
    ['leaves','Leaves','Fork de Paper focado em desempenho'], ['canvas','Canvas','Servidor experimental'],
    ['aspaper','ASPaper','Fork compatível com Paper'], ['legacy_fabric','Legacy Fabric','Fabric para versões antigas'],
    ['loohp_limbo','LooHP Limbo','Servidor limbo'], ['nanolimbo','NanoLimbo','Servidor limbo leve'],
    ['divinemc','DivineMC','Fork otimizado de Minecraft'], ['magma','Magma','Forge com suporte a plugins'],
    ['leaf','Leaf','Fork de Paper'], ['velocity_ctd','Velocity CTD','Build alternativa do Velocity'],
    ['youer','Youer','Servidor compatível com múltiplas APIs'], ['pluto','Pluto','Servidor experimental'],
  ].map(([id,name,description]) => ({id,name,description,icon_url:`https://s3.mcjars.app/icons/${id}.png`}));
  let serverProfiles:ServerSummary[] = [];
  let switchingServer = false;
  let activeTab:'overview'|'servers'|'content'|'worlds'|'manage'|'config'|'setup' = 'overview';
  let worlds:WorldSummary[] = [];
  let worldsLoading = false;
  let worldBusy = false;
  let worldName = '';
  let worldSeed = '';
  let worldType = 'minecraft:normal';
  let terrariaWorldSize = 2;
  let terrariaWorldDifficulty = 0;
  let worldTarget = '';
  let selectedWorld = '';
  let worldSearch = '';
  let worldAction:'create'|'duplicate'|'rename'|'' = '';
  let metricHistory:MetricPoint[] = [];
  let networkResult:NetworkDiagnostic|null = null;
  let networkChecking = false;

  let contentKind = 'mods';
  let contentLoader = 'fabric';
  let contentVersion = '';
  let content:ContentItem[] = [];
  let contentFilter = '';
  let visibleContent:ContentItem[] = [];
  let results:ContentResult[] = [];

  let setup: SetupConfig = {
    server_name:'Meu Servidor Minecraft',
    server_dir:'~/Minecraft/Servidor',
    memory_limit_gb:4,
    loader:'vanilla',
    base_loader:'',
    kind:'manual',
  };


  let setupVersion = '';
  let setupJavaMajor = 21;
  let setupError = '';
  let terrariaSteam:TerrariaSteamInfo|null = null;
  let terrariaSteamLoading = false;
  let useSteamTerraria = false;
  let contentUploadInput:HTMLInputElement | undefined;
  let contentUploading = false;
  let configSection:'server'|'properties'|'terraria'|'files'|'e4all'|'integrations'|'backups'|'transfer'|'monitoring'|'updates' = 'server';
  let terrariaWorldConfig:TerrariaWorldConfig = {
    name:'Meu mundo Terraria', size:'medium', difficulty:'classic', seed:'', world_path:'Worlds/ShadowPainel.wld',
    max_players:8, port:7777, password:'', motd:'Servidor ShadowPainel', upnp:false, secure:true,
  };
  let terrariaWorlds:TerrariaWorld[] = [];
  let terrariaConfigLoading = false;
  let terrariaWorldsLoading = false;
  let terrariaConfigSaving = false;
  let terrariaConfigLoaded = false;

  let loading = false;
  let notice = '';
  let lastFriendlyLog = '';
  let noticeActions:{ label:string; run:()=>void|Promise<void> }[] = [];
  let saved = false;
  let command = '';
  let commandHistory:string[] = [];
  let commandHistoryIndex = -1;
  let logFilter:'all'|'player'|'warning'|'error' = 'all';
  const commandSuggestions = ['list','stop','save-all','whitelist list','time set day','weather clear','seed','tps'];
  const terrariaCommandSuggestions = ['help','playing','save','exit','exit-nosave','say ','dawn','noon','dusk','midnight'];
  let consoleQuery = '';
  let consoleViewHidden = false;
  let newConsoleLines = 0;
  let booted = false;

  $: filteredLogs = (consoleViewHidden ? [] : server.logs).filter(log => logFilter === 'all'
    || (logFilter === 'warning' && log.kind === 'warning')
    || (logFilter === 'error' && log.kind === 'error')
    || (logFilter === 'player' && /joined the game|left the game| entrou\b| saiu\b|<[^>]+>/.test(log.text)))
    .filter(log => !consoleQuery.trim() || `${log.time} ${log.text}`.toLowerCase().includes(consoleQuery.trim().toLowerCase()));
  $: activeCommandSuggestions = server.kind === 'terraria' ? terrariaCommandSuggestions : commandSuggestions;

  let selectedItems: Set<string> = new Set();

  let deleteOpen = false;
  let deleteStep: 1 | 2 = 1;
  let deleteName = '';
  let deleteAck = false;
  let deleting = false;

  let catalogOpen = false;
  let catalogDetail:ContentResult | null = null;
  let catalogLoading = false;
  let catalogError = '';
  let catalogQuery = '';
  let catalogCategory = 'all';
  let showCatalogFilters = false;
  let catalogOffset = 0;
  let catalogHasMore = true;
  let catalogLoadingMore = false;
  let catalogRequest = 0;
  let catalogSentinel:HTMLDivElement | undefined;
  let catalogScroll:HTMLDivElement | undefined;
  let catalogObserver:IntersectionObserver | undefined;
  let consoleEl:HTMLDivElement | undefined;
  let consolePinned = true;
  let iconInput:HTMLInputElement | undefined;
  let jarInput:HTMLInputElement | undefined;
  let jarImporting = false;
  let worldImportInput:HTMLInputElement | undefined;
  let worldImporting = false;
  let terrariaExecutable = '';
  let terrariaVersions:TerrariaVersion[] = [];
  let workshopQuery = '';
  let workshopResults:TerrariaWorkshopItem[] = [];
  let workshopLoading = false;
  let workshopInstalling = false;
  let workshopSelected = new Set<string>();

  let catalogSelected: Set<string> = new Set();
  let catalogSources:Record<string,string> = {};
  let modVersions: ModVersion[] = [];
  let modVersionsRequest = 0;
  let selectedModVersion = '';
  let selectedModVersions:Record<string,string> = {};
  let installingBatch = false;

  let e4status: E4allStatus | null = null;
  let checkingE4 = false;
  let e4allLink = '';
  let e4allLinkSource = '';
  let e4allLinkLoading = false;
  let e4allActive = false;
  let e4allCheckedAt = '';
  let e4allQrSvg = '';
  let e4allStatusLabel = 'AGUARDANDO';
  let resolvedE4allLink = '';
  let resolvedE4allSource = '';
  $: resolvedE4allLink = server.e4all.use_e4all ? (server.e4all_link || e4allLink) : '';
  $: resolvedE4allSource = server.e4all_link ? 'console do servidor' : e4allLinkSource;
  $: setupPathConflict = server.installed && sameDir(setup.server_dir, server.server_dir);
  $: setupJavaMajor = javaMajorForVersion(setupVersion);
  $: visibleContent = contentFilter.trim()
    ? content.filter(item => `${item.title || ''} ${item.filename}`.toLowerCase().includes(contentFilter.trim().toLowerCase()))
    : content;
  $: duplicateContent = content.filter((item, index, all) => {
    const key = item.project_id || (item.title || '').trim().toLowerCase();
    return Boolean(key) && all.findIndex(candidate => (candidate.project_id || (candidate.title || '').trim().toLowerCase()) === key) !== index;
  });

  let launcherCandidates: LauncherCandidate[] = [];
  let scanningLaunchers = false;

  let contentSource:'modrinth'|'curseforge' = 'modrinth';
  let cfStatus:CurseForgeStatus|null = null;
  let cfKey = '';
  let cfSaving = false;
  let cfChecking = false;
  let shadowTunnel:ShadowTunnel = { name:'', status:'', public_tcp_address:'', public_udp_address:'', local_destination:'127.0.0.1:25565', local_type:'tcp' };
  let shadowTunnelLoading = false;
  let shadowTunnelError = '';
  let playit:PlayitStatus = { installed:false, running:false, message:'', docs_url:'https://playit.gg/download' };
  let playitExecutable = '';
  let playitLoading = false;
  let playitError = '';

  let backups:BackupItem[] = [];
  let backupsLoaded = false;
  let backupsLoading = false;
  let backupName = '';
  let backupCreating = false;
  let backupPendingDelete = '';
  let backupPendingRestore = '';
  let autoBackupSaving = false;

  let exportBusy = false;
  let exportPath = '';
  let transferDir = '~/Minecraft/ServidorImportado';
  let transferImporting = false;
  let transferInput:HTMLInputElement | undefined;

  let helpOpen = false;
  let javaPreparing = false;
  let whitelist:WhitelistView = { entries:[], enabled:false, online_mode:true };
  let whitelistLoaded = false;
  let whitelistLoading = false;
  let whitelistName = '';
  let whitelistSaving = false;
  let updateInfo:UpdateInfo|null = null;
  let updateChecking = false;
  let updateApplying = false;
  let updateError = '';
  let undoToken = '';
  let undoLabel = '';
  let undoKind:'content'|'backup' = 'content';
  let contentDeleteOpen = false;
  let deletingContent = false;
  let contentUpdates:ContentUpdate[] = [];
  let updateModalOpen = false;
  let updateCheckingContent = false;
  let updateInstallingContent = false;
  let selectedContentUpdates = new Set<string>();

  let setupMode:string = 'manual';
  let modpackSource:'modrinth'|'curseforge' = 'modrinth';
  let modpackQuery = '';
  let modpackVersionFilter = '';
  let modpackLoaderFilter = '';
  let modpackResults:ContentResult[] = [];
  let modpackLoading = false;
  let modpackRequest = 0;
  let modpackVersionRequest = 0;
  let modpackError = '';
  let modpackSelected:ContentResult|null = null;
  let modpackVersions:ModVersion[] = [];
  let modpackVersionsLoading = false;
  let modpackVersion = '';
  let modpackInstalling = false;
  let modpackAcceptEula = false;

  let props: ServerProperties = {
    motd:'Servidor ShadowPainel', max_players:20, gamemode:'survival', difficulty:'easy',
    white_list:false, online_mode:true, allow_flight:false, force_gamemode:false,
    spawn_protection:0, require_resource_pack:false, resource_pack:'', resource_pack_prompt:'',
    view_distance:10, simulation_distance:10, pvp:true, spawn_monsters:true,
    spawn_animals:true, generate_structures:true, hardcore:false, enable_command_block:false,
    allow_nether:true, level_name:'world', level_seed:'', level_type:'minecraft:normal',
    server_port:25565, icon_exists:false, timezone:'America/Sao_Paulo', java_version:'Java 21',
  };
  let loadingProps = false;
  let savedProps = false;
  let serverFiles:ServerFileEntry[] = [];
  let filePath = '';
  let fileLoading = false;
  let fileSaving = false;
  let selectedFile = '';
  let fileContent = '';
  let fileDirty = false;
  let fileEditorEl: HTMLTextAreaElement | undefined;
  let fileHighlightEl: HTMLPreElement | undefined;

  function handleConsoleScroll() {
    if (!consoleEl) return;
    consolePinned = consoleEl.scrollHeight - consoleEl.scrollTop - consoleEl.clientHeight < 48;
  }
  function scrollConsoleToEnd() {
    consolePinned = true;
    newConsoleLines = 0;
    requestAnimationFrame(() => { if (consoleEl) consoleEl.scrollTop = consoleEl.scrollHeight; });
  }
  async function copyConsole() {
    const text = filteredLogs.map(log => `[${log.time}] ${log.text}`).join('\n');
    if (!text) { notice = 'Não há linhas visíveis para copiar.'; return; }
    try {
      await navigator.clipboard.writeText(text);
      notice = `${filteredLogs.length} linha(s) copiadas.`;
    } catch { notice = 'Não foi possível copiar o console. Selecione o texto manualmente.'; }
  }
  function downloadConsole() {
    const text = filteredLogs.map(log => `[${log.time}] ${log.text}`).join('\n') + '\n';
    if (!text.trim()) { notice = 'Não há linhas visíveis para baixar.'; return; }
    const blob = new Blob([text], {type:'text/plain;charset=utf-8'});
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `${server.server_name.replace(/[^a-z0-9_-]+/gi, '-') || 'servidor'}-console.txt`;
    link.click();
    URL.revokeObjectURL(url);
    notice = 'Console baixado em arquivo .txt.';
  }
  function clearConsoleView() {
    consoleViewHidden = true;
    notice = 'Console limpo apenas nesta visualização. As novas linhas voltarão a aparecer.';
  }
  function sendQuickCommand(value:string) {
    if (server.external_console) {
      notice = 'Este servidor usa o console real do Windows. Digite o comando na janela cmd.';
      return;
    }
    command = value;
    sendCommand();
  }
  afterUpdate(() => {
    if (consoleEl && consolePinned) consoleEl.scrollTop = consoleEl.scrollHeight;
  });

  async function uploadServerIcon(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    if (file.type !== 'image/png') { notice = 'O ícone precisa ser um arquivo PNG.'; return; }
    const dataUrl = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(new Error('Falha ao ler o ícone.'));
      reader.readAsDataURL(file);
    });
    try {
      const result = await api<{message?:string}>('/server/icon', json({data_url:dataUrl}));
      notice = result.message || 'Ícone salvo. Reinicie o servidor para aplicar.';
      await loadServerProperties();
    } catch (e) {
      notice = e instanceof Error ? e.message : 'Falha ao salvar o ícone.';
    } finally {
      input.value = '';
    }
  }

  async function importServerJar(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    if (!file.name.toLowerCase().endsWith('.jar')) {
      setNotice('Escolha um arquivo .jar baixado do Minecraft ou do seu modloader.');
      return;
    }
    if (!setup.server_name.trim() || !setup.server_dir.trim()) {
      setNotice('Informe o nome e a pasta do servidor antes de importar o server.jar.');
      return;
    }
    if (!setupVersion) {
      setNotice('Escolha a versão do Minecraft antes de importar o server.jar.');
      return;
    }
    if (setupPathConflict) {
      setNotice('Esta pasta pertence ao servidor ativo. Escolha outra pasta para importar o jar.');
      return;
    }
    if (file.size > 256 * 1024 * 1024) {
      setNotice('O server.jar não pode passar de 256 MB.');
      return;
    }

    jarImporting = true;
    notice = '';
    noticeActions = [];
    try {
      const params = new URLSearchParams({
        server_name: setup.server_name.trim(),
        version: setupVersion,
        loader: setup.loader,
        base_loader: setup.base_loader,
        server_dir: setup.server_dir.trim(),
        memory_limit_gb: String(setup.memory_limit_gb),
        filename: file.name,
      });
      const response = await fetch(`/api/server/import-jar?${params}`, {
        method:'POST',
        headers:{'Content-Type':'application/java-archive'},
        body:file,
      });
      const text = await response.text();
      let data:any = {};
      if (text) {
        try { data = JSON.parse(text); }
        catch { if (response.ok) throw new Error('Resposta inválida do servidor.'); }
      }
      if (!response.ok) throw new Error(
        typeof data.error === 'string' ? data.error : (text || `Erro ${response.status}`)
      );
      server = data as Server;
      activeTab = 'overview';
      setNotice('server.jar importado. Aceite a EULA e inicie o servidor.');
      await loadContent();
      await loadServers();
    } catch(e) {
      fail(e, 'Falha ao importar o server.jar.', [
        { label:'Escolher outro arquivo', run:()=>jarInput?.click() },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    } finally {
      jarImporting = false;
    }
  }

  const api = async <T=unknown>(path:string, options?:RequestInit):Promise<T> => {
    const response = await fetch(`/api${path}`, options);
    const text = await response.text();
    let data:any = {};
    try { data = text ? JSON.parse(text) : {}; }
    catch { throw new Error(`Resposta inválida (${response.status})`); }
    if (!response.ok) throw new Error(
      typeof data.error === 'string' ? data.error : `Erro ${response.status}`
    );
    return data as T;
  };
  const json = (value:unknown):RequestInit => ({
    method:'POST',
    headers:{'Content-Type':'application/json'},
    body:JSON.stringify(value)
  });

  function sameDir(left:string, right:string) {
    return left.trim().replace(/[\\/]+$/, '') === right.trim().replace(/[\\/]+$/, '');
  }

  function javaMajorForVersion(version:string) {
    const parts = version.split(/[^0-9]+/).filter(Boolean).map(Number);
    if (!parts.length) return 21;
    if (parts[0] === 1) {
      const minor = parts[1] ?? 21;
      const patch = parts[2] ?? 0;
      if (minor >= 21 || (minor === 20 && patch >= 5)) return 21;
      return minor >= 17 ? 17 : 8;
    }
    if (parts[0] >= 26) return 25;
    return parts[0] >= 21 ? 21 : 17;
  }

  function setNotice(message:string, actions:{ label:string; run:()=>void|Promise<void> }[] = []) {
    notice = message;
    noticeActions = actions;
  }

  function fail(error:unknown, fallback:string, actions:{ label:string; run:()=>void|Promise<void> }[] = []) {
    setNotice(error instanceof Error ? error.message : fallback, actions);
  }

  function dismissNotice() {
    notice = '';
    noticeActions = [];
  }

  function healthText(level:HealthLevel) {
    return level === 'danger' ? 'Ação necessária' : level === 'warn' ? 'Atenção' : 'Tudo certo';
  }

  function humanizeLog(text:string) {
    const lower = text.toLowerCase();
    if (lower.includes('done (') || lower.includes('finished loading')) return 'Servidor iniciado e pronto para receber jogadores.';
    if (lower.includes('joined the game')) return 'Um jogador entrou no servidor.';
    if (lower.includes('left the game')) return 'Um jogador saiu do servidor.';
    if (lower.includes('starting minecraft server version')) return 'Preparando o servidor Minecraft…';
    if (lower.includes('preparing spawn area')) return 'Gerando o mundo e preparando o spawn…';
    if (lower.includes('stopping server')) return 'Salvando o mundo e parando o servidor…';
    if (lower.includes('address already in use')) return 'A porta está ocupada. Use outra porta nas configurações.';
    if (lower.includes('outofmemory') || lower.includes('java heap space')) return 'Falta memória. Aumente o limite de RAM do servidor.';
    if (lower.includes('unsupportedclassversion')) return 'A versão do Java é incompatível. Use “Preparar Java automaticamente”.';
    if (lower.includes('e4all') && lower.includes('domain')) return 'Link do e4all atualizado. Compartilhe com os jogadores.';
    if (lower.includes('failed to download') || lower.includes('connection reset')) return 'Uma conexão falhou. Verifique a internet e tente novamente.';
    if (lower.includes('could not load') || lower.includes('incompatible mod')) return 'Um mod não carregou. Veja o nome no console.';
    if (lower.includes('error') || lower.includes('exception')) return 'O servidor registrou um erro. Abra o console para ver os detalhes.';
    return '';
  }

  async function ensureJava(version = setupVersion || server.version) {
    if (javaPreparing) return;
    javaPreparing = true;
    setNotice('Preparando o Java adequado. Isso pode baixar um runtime na primeira vez.');
    try {
      server = await api<Server>('/java/ensure', json({version}));
      setNotice(`Java ${server.java_major ?? server.required_java_major} pronto.`);
    } catch(e) {
      fail(e, 'Não foi possível preparar o Java.', [
        { label:'Tentar novamente', run:()=>ensureJava(version) },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
    javaPreparing = false;
  }

  async function openServerFolder() {
    try {
      const result = await api<{path?:string}>('/server/open-folder', {method:'POST'});
      notice = result.path ? `Pasta do servidor aberta: ${result.path}` : 'Pasta do servidor aberta.';
    } catch(e) {
      fail(e, 'Não foi possível abrir a pasta do servidor.');
    }
  }

  async function openTerrariaBatch() {
    try {
      const result = await api<{path?:string}>('/server/open-bat', {method:'POST'});
      notice = result.path ? `start-server.bat aberto: ${result.path}` : 'start-server.bat aberto em uma janela do Windows.';
      setTimeout(() => { void refresh(); }, 1200);
    } catch(e) {
      fail(e, 'Não foi possível abrir o start-server.bat do Terraria.');
    }
  }

  function escapeHtml(value:string) {
    return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#039;');
  }
  function fileLanguage(path:string) {
    const extension = path.split('.').pop()?.toLowerCase() || 'text';
    return ['json','js','ts','yaml','yml','toml','cfg','properties','xml','ini','conf'].includes(extension) ? extension : 'text';
  }
  function highlightCode(value:string, path = selectedFile) {
    const language = fileLanguage(path);
    if (language === 'text') return escapeHtml(value) || ' ';
    const tokenPattern = /("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|(#[^\n]*|\/\/[^\n]*)|\b(true|false|null|undefined)\b|\b(\d+(?:\.\d+)?)\b/g;
    let output = '';
    let cursor = 0;
    for (const match of value.matchAll(tokenPattern)) {
      const index = match.index ?? 0;
      output += escapeHtml(value.slice(cursor, index));
      const token = escapeHtml(match[0]);
      const isKey = Boolean(match[1] && /^\s*:/.test(value.slice(index + match[0].length)));
      const className = match[2] ? 'syntax-comment' : match[3] ? 'syntax-boolean' : match[4] ? 'syntax-number' : isKey ? 'syntax-key' : 'syntax-string';
      output += `<span class="${className}">${token}</span>`;
      cursor = index + match[0].length;
    }
    output += escapeHtml(value.slice(cursor));
    if (language === 'xml') output = output.replace(/(&lt;\/?[\w:-]+)/g, '<span class="syntax-tag">$1</span>').replace(/([\w:-]+)(=)/g, '<span class="syntax-key">$1</span>$2');
    return output || ' ';
  }
  function syncFileEditorScroll() {
    if (!fileEditorEl || !fileHighlightEl) return;
    fileHighlightEl.scrollTop = fileEditorEl.scrollTop;
    fileHighlightEl.scrollLeft = fileEditorEl.scrollLeft;
  }

  async function loadServerFiles(path = filePath) {
    if (fileLoading) return;
    fileLoading = true;
    try {
      const data = await api<{path:string; entries:ServerFileEntry[]}>(`/server/files?path=${encodeURIComponent(path)}`);
      filePath = data.path || '';
      serverFiles = data.entries || [];
    } catch(e) { fail(e, 'Não foi possível listar os arquivos do servidor.'); }
    finally { fileLoading = false; }
  }
  async function openServerFile(entry:ServerFileEntry) {
    if (entry.directory) { await loadServerFiles(entry.path); return; }
    if (fileDirty && !window.confirm('Há alterações não salvas. Descartar e abrir outro arquivo?')) return;
    try {
      const data = await api<{path:string; content:string}>('/server/file/read', json({path:entry.path}));
      selectedFile = data.path; fileContent = data.content; fileDirty = false;
    } catch(e) { fail(e, 'Não foi possível abrir esse arquivo.'); }
  }
  async function saveServerFile() {
    if (!selectedFile || fileSaving) return;
    fileSaving = true;
    try {
      await api('/server/file/write', json({path:selectedFile, content:fileContent}));
      fileDirty = false;
      setNotice(`Arquivo ${selectedFile} salvo.`);
    } catch(e) { fail(e, 'Não foi possível salvar o arquivo.'); }
    finally { fileSaving = false; }
  }
  function parentFilePath() {
    const parts = filePath.split('/').filter(Boolean);
    parts.pop();
    return parts.join('/');
  }
  async function openContentFolder(kind:string) {
    try {
      await api('/server/open-content-folder', json({kind}));
    } catch(e) {
      fail(e, 'Não foi possível abrir a pasta de conteúdo.');
    }
  }

  async function openExportFolder() {
    try {
      await api('/server/open-export-folder', {method:'POST'});
    } catch(e) {
      fail(e, 'Não foi possível abrir a pasta Downloads.');
    }
  }

  async function exportServerPackage() {
    if (exportBusy) return;
    exportBusy = true;
    exportPath = '';
    try {
      const data = await api<{path:string;filename:string;size:number}>('/server/export', {method:'POST'});
      exportPath = data.path;
      setNotice(`Exportação pronta: ${data.filename} (${formatBytes(data.size)}).`, [
        { label:'Abrir Downloads', run:openExportFolder },
      ]);
    } catch(e) {
      fail(e, 'Falha ao exportar o servidor.', [
        { label:'Tentar novamente', run:exportServerPackage },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
    exportBusy = false;
  }

  function chooseServerExportFile() {
    if (transferImporting) return;
    transferInput?.click();
  }

  async function importServerPackage() {
    if (transferImporting) return;
    const file = transferInput?.files?.[0];
    if (!file) {
      setNotice('Escolha o arquivo ZIP exportado pelo ShadowPainel.');
      transferInput?.click();
      return;
    }
    if (!transferDir.trim()) {
      setNotice('Informe uma pasta de destino vazia para o servidor importado.');
      return;
    }
    if (server.status !== 'offline' || server.installing) {
      setNotice('Pare o servidor e aguarde instalações antes de importar.');
      return;
    }
    if (!file.name.toLowerCase().endsWith('.zip')) {
      setNotice('O arquivo precisa ser um ZIP exportado pelo ShadowPainel.');
      return;
    }
    if (file.size > 32 * 1024 * 1024 * 1024) {
      setNotice('O ZIP não pode passar de 32 GB.');
      return;
    }
    transferImporting = true;
    try {
      const response = await fetch(`/api/server/import-export?server_dir=${encodeURIComponent(transferDir.trim())}`, {
        method:'POST',
        body:file,
      });
      const text = await response.text();
      let data:any = {};
      if (text) {
        try { data = JSON.parse(text); }
        catch { if (response.ok) throw new Error('Resposta inválida do servidor.'); }
      }
      if (!response.ok) throw new Error(
        typeof data.error === 'string' ? data.error : (text || `Erro ${response.status}`)
      );
      server = data as Server;
      exportPath = '';
      transferDir = '';
      if (transferInput) transferInput.value = '';
      backupsLoaded = false;
      backups = [];
      contentVersion = server.version || contentVersion;
      if (server.base_loader || server.loader) contentLoader = server.base_loader || server.loader;
      activeTab = 'overview';
      await loadServers();
      await loadContent();
      await loadE4allLink();
      setNotice(`Servidor "${server.server_name}" importado e ativado.`);
    } catch(e) {
      fail(e, 'Falha ao importar o servidor.', [
        { label:'Tentar novamente', run:importServerPackage },
        { label:'Escolher outro ZIP', run:chooseServerExportFile },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    } finally {
      transferImporting = false;
    }
  }

  async function useNextPort() {
    try {
      if (!(await loadServerProperties())) throw new Error('Não consegui ler o server.properties atual. Abra a pasta e tente novamente.');
      const data = await api<{port:number|null}>('/server/next-port', json({current:props.server_port}));
      if (!data.port) throw new Error('Não encontrei uma porta livre próxima. Escolha outra manualmente.');
      props.server_port = data.port;
      await saveServerProperties();
      setNotice(`Porta alterada para ${data.port}. Inicie o servidor para aplicar.`);
    } catch(e) {
      fail(e, 'Não foi possível encontrar outra porta.');
    }
  }

  async function checkNetwork() {
    if (networkChecking) return;
    networkChecking = true;
    networkResult = null;
    try {
      networkResult = await api<NetworkDiagnostic>('/network/diagnose');
    } catch(e) {
      fail(e, 'Não foi possível testar a rede.', [
        { label:'Tentar novamente', run:checkNetwork },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
    networkChecking = false;
  }

  async function loadWhitelist(force = false) {
    if (whitelistLoading || (!force && whitelistLoaded)) return;
    whitelistLoading = true;
    try {
      whitelist = await api<WhitelistView>('/whitelist');
      whitelistLoaded = true;
    } catch(e) {
      console.error('Falha ao carregar whitelist', e);
    }
    whitelistLoading = false;
  }

  async function addWhitelist(forceOffline = false) {
    const name = whitelistName.trim();
    if (!name || whitelistSaving) return;
    whitelistSaving = true;
    try {
      whitelist = await api<WhitelistView>('/whitelist/add', json({
        name, online_mode: forceOffline ? false : props.online_mode,
      }));
      props.white_list = true;
      whitelistName = '';
      setNotice(`${name} foi convidado. A whitelist já está ativada.`);
    } catch(e) {
      fail(e, 'Não foi possível convidar o jogador.', [
        { label:'Adicionar conta offline', run:()=>addWhitelist(true) },
      ]);
    }
    whitelistSaving = false;
  }

  async function removeWhitelist(name:string) {
    try {
      whitelist = await api<WhitelistView>('/whitelist/remove', json({name}));
      setNotice(`${name} foi removido da whitelist.`);
    } catch(e) {
      fail(e, 'Não foi possível remover o jogador.');
    }
  }

  async function toggleWhitelist() {
    try {
      whitelist = await api<WhitelistView>('/whitelist/toggle', json({enabled: !whitelist.enabled}));
      props.white_list = whitelist.enabled;
      setNotice(whitelist.enabled ? 'Whitelist ativada: só amigos convidados entram.' : 'Whitelist desativada: qualquer jogador pode entrar.');
    } catch(e) {
      fail(e, 'Não foi possível alterar a whitelist.');
    }
  }

  async function toggleAutoBackup() {
    if (autoBackupSaving) return;
    autoBackupSaving = true;
    try {
      server = await api<Server>('/backups/auto', json({enabled: !server.auto_backup}));
      setNotice(server.auto_backup ? 'Backups automáticos ativados antes de instalar conteúdo.' : 'Backups automáticos desativados.');
    } catch(e) {
      fail(e, 'Não foi possível alterar os backups automáticos.');
    }
    autoBackupSaving = false;
  }

  async function restoreBackup(name:string) {
    try {
      const data = await api<{message:string; items:BackupItem[]}>('/backups/restore', json({name}));
      backups = data.items || [];
      backupPendingRestore = '';
      setNotice(data.message || `Backup ${name} restaurado.`);
    } catch(e) {
      fail(e, 'Não foi possível restaurar o backup.');
    }
  }

  function rememberUndo(token:string, label:string, kind:'content'|'backup') {
    undoToken = token;
    undoLabel = label;
    undoKind = kind;
  }

  async function undoLast() {
    if (!undoToken) return;
    try {
      await api('/trash/restore', json({token:undoToken}));
      setNotice(`${undoLabel} desfeito.`);
      undoToken = '';
      undoLabel = '';
      if (undoKind === 'content') await loadContent();
      else await loadBackups(true);
    } catch(e) {
      fail(e, 'Não foi possível desfazer.');
    }
  }

  async function checkUpdates(): Promise<UpdateInfo|null> {
    if (updateChecking) return updateInfo;
    updateChecking = true;
    updateError = '';
    let result: UpdateInfo|null = null;
    try {
      result = await api<UpdateInfo>('/update/check');
      updateInfo = result;
    } catch(e) {
      updateError = e instanceof Error ? e.message : 'Não foi possível consultar atualizações.';
    }
    updateChecking = false;
    return result;
  }

  async function installUpdate() {
    if (updateApplying) return;
    updateApplying = true;
    updateError = '';
    try {
      const data = await api<{message:string; version:string}>('/update/install', {method:'POST'});
      setNotice(data.message, [
        { label:'Verificar novamente', run:async()=>{ await checkUpdates(); } },
      ]);
      await checkUpdates();
    } catch(e) {
      updateError = e instanceof Error ? e.message : 'Não foi possível iniciar a atualização.';
    }
    updateApplying = false;
  }

  async function rollbackUpdate() {
    if (updateApplying) return;
    updateApplying = true;
    updateError = '';
    try {
      const data = await api<{message:string}>('/update/rollback', {method:'POST'});
      setNotice(data.message);
    } catch(e) {
      updateError = e instanceof Error ? e.message : 'Não foi possível reverter a atualização.';
    }
    updateApplying = false;
  }

  async function shareE4all() {
    if (!resolvedE4allLink) return;
    const text = `Entre no meu servidor Minecraft: ${resolvedE4allLink}`;
    if (navigator.share) {
      try { await navigator.share({ title:'Servidor Minecraft', text, url:resolvedE4allLink }); return; }
      catch { /* usuário cancelou: cai no copiar */ }
    }
    await copyE4allLink();
  }

  function shareWhatsApp() {
    if (!resolvedE4allLink) return;
    const text = encodeURIComponent(`Entre no meu servidor Minecraft: ${resolvedE4allLink}`);
    window.open(`https://wa.me/?text=${text}`, '_blank', 'noopener,noreferrer');
  }

  async function shareDiscord() {
    if (!resolvedE4allLink) return;
    const text = `Entre no meu servidor Minecraft: ${resolvedE4allLink}`;
    try {
      await navigator.clipboard.writeText(text);
      setNotice('Convite copiado. Cole no Discord ou em outra conversa.');
    } catch {
      setNotice(text);
    }
  }

  function openSetup(newInstall = false) {
    setupError = '';
    activeTab = 'setup';
    if (newInstall && server.installed) {
      if (setupPathConflict) {
        setup.server_dir = `${server.server_dir.replace(/[\\/]+$/, '')}-2`;
      }
      if (!setup.server_name.trim() || setup.server_name === server.server_name) {
        setup.server_name = `${server.server_name} 2`;
      }
    }
    if (setup.kind === 'terraria') detectTerrariaSteam();
  }

  async function detectTerrariaSteam() {
    if (terrariaSteamLoading) return;
    terrariaSteamLoading = true;
    try {
      terrariaSteam = await api<TerrariaSteamInfo>('/terraria/steam');
      useSteamTerraria = Boolean(terrariaSteam.terraria_installed);
      if (terrariaSteam.terraria_version && setup.kind === 'terraria' && setupVersion === '1.4.6.1') {
        setupVersion = terrariaSteam.terraria_version;
      }
    } catch {
      terrariaSteam = null;
    } finally {
      terrariaSteamLoading = false;
    }
  }

  function openTerrariaWorkshop() {
    const webUrl = terrariaSteam?.workshop_url || 'https://steamcommunity.com/app/1281930/workshop/';
    window.location.href = `steam://openurl/${webUrl}`;
  }

  async function searchTerrariaWorkshop() {
    if (workshopQuery.trim().length < 2) { setNotice('Digite pelo menos 2 caracteres para pesquisar na Workshop.'); return; }
    workshopLoading = true;
    try {
      const data = await api<{items:TerrariaWorkshopItem[]}>('/terraria/workshop/search', json({query:workshopQuery.trim(), page:1}));
      workshopResults = data.items || [];
      workshopSelected = new Set();
      if (!workshopResults.length) setNotice('Nenhum mod encontrado na Steam Workshop.');
    } catch(e) { fail(e, 'Não foi possível pesquisar na Steam Workshop.'); }
    finally { workshopLoading = false; }
  }

  async function installTerrariaWorkshop() {
    if (!workshopSelected.size) { setNotice('Selecione pelo menos um mod da Workshop.'); return; }
    workshopInstalling = true;
    try {
      const result = await api<{message:string}>('/terraria/workshop/install', json({ids:[...workshopSelected]}));
      setNotice(result.message || 'Mods da Workshop adicionados.');
      workshopSelected = new Set();
      await loadContent();
    } catch(e) { fail(e, 'Não foi possível instalar os mods da Workshop.'); }
    finally { workshopInstalling = false; }
  }

  async function uploadTerrariaMod(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    contentUploading = true;
    try {
      const params = new URLSearchParams({kind:'mods', filename:file.name});
      await api(`/content/upload?${params}`, {method:'POST', body:file});
      setNotice(`Mod ${file.name} adicionado à pasta Mods. Ative-o no tModLoader.`);
      await loadContent();
    } catch(e) {
      fail(e, 'Não foi possível adicionar o mod Terraria.');
    } finally {
      contentUploading = false;
      input.value = '';
    }
  }

  async function refresh() {
    try {
      const fresh = await api<Server>('/state');
      const previousLogs = server.logs;
      const previousTail = previousLogs[previousLogs.length - 1];
      const freshTail = fresh.logs[fresh.logs.length - 1];
      const hasNewConsoleLine = !!freshTail && (!previousTail
        || freshTail.time !== previousTail.time
        || freshTail.text !== previousTail.text);
      if (hasNewConsoleLine) {
        if (consolePinned) newConsoleLines = 0;
        else newConsoleLines = Math.min(999, newConsoleLines + Math.max(1, fresh.logs.length - previousLogs.length));
      }
      const editingServerConfig = activeTab === 'config' && configSection === 'server';
      server = editingServerConfig
        ? {
            ...fresh,
            server_name: server.server_name,
            version: server.version,
            loader: server.loader,
            base_loader: server.base_loader,
            server_dir: server.server_dir,
            memory_limit_gb: server.memory_limit_gb,
            java_path: server.java_path,
            auto_backup: server.auto_backup,
          }
        : fresh;
      consoleViewHidden = false;
      metricHistory = [...metricHistory, { time:new Date().toLocaleTimeString('pt-BR'), cpu:fresh.cpu_percent, memory:fresh.memory_mb, players:fresh.players }].slice(-60);
      if (booted === false) {
        booted = true;
        if (!fresh.installed) openSetup(false);
        if (fresh.loader) contentLoader = fresh.loader;
      }
      if (!contentVersion && fresh.version) contentVersion = fresh.version;
    } catch {
      fail('Núcleo Rust offline ou ainda iniciando.', 'Núcleo Rust offline ou ainda iniciando.', [
        { label:'Tentar novamente', run:refresh },
      ]);
    }
  }

  async function loadServers() {
    try {
      const data = await api<{servers:ServerSummary[]}>('/servers');
      serverProfiles = data.servers || [];
    } catch(e) {
      fail(e, 'Não foi possível carregar os servidores.', [
        { label:'Tentar novamente', run:loadServers },
      ]);
    }
  }

  async function switchServer(server_dir:string) {
    if (!server_dir || server_dir === server.server_dir) return;
    switchingServer = true;
    try {
      server = await api<Server>('/servers/switch', json({server_dir}));
      loadCommandHistory();
      exportPath = '';
      contentVersion = server.version || contentVersion;
      if (server.base_loader || server.loader) contentLoader = server.base_loader || server.loader;
      activeTab = server.installed ? 'overview' : 'setup';
      notice = `Servidor ativo: ${server.server_name}.`;
      await loadServers();
      await loadContent();
      await loadE4allLink();
    } catch(e) {
      fail(e, 'Não foi possível trocar de servidor.', [
        { label:'Tentar novamente', run:()=>switchServer(server_dir) },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
      await loadServers();
    }
    switchingServer = false;
  }

  async function startParallelServer(server_dir:string) {
    try {
      await api('/servers/start', json({server_dir}));
      notice = 'Servidor iniciado em paralelo. O servidor selecionado continua disponível.';
      await loadServers();
    } catch(e) {
      fail(e, 'Não foi possível iniciar o servidor em paralelo.');
    }
  }

  async function stopParallelServer(server_dir:string) {
    try {
      await api('/servers/stop', json({server_dir}));
      notice = 'Solicitação de parada enviada ao servidor paralelo.';
      await loadServers();
    } catch(e) {
      fail(e, 'Não foi possível parar o servidor paralelo.');
    }
  }

  async function loadVersions() {
    try {
      const data = await api<{versions:Version[]}>('/minecraft/versions');
      versions = data.versions.filter(v => v.kind === 'release');
      if (!setupVersion && versions.length) {
        setupVersion = server.version || versions[0].id;
      }
      if (!contentVersion && versions.length) {
        contentVersion = server.version || versions[0].id;
      }
    } catch(e) {
      fail(e, 'Não foi possível ler versões. Verifique a internet.', [
        { label:'Tentar novamente', run:loadVersions },
      ]);
    }
  }

  async function loadServerTypes() {
    try {
      const data = await api<{types:ServerTypeOption[]}>('/server/types');
      if (data.types?.length) serverTypes = data.types;
    } catch {
      // A lista local permite abrir o assistente mesmo sem rede.
    }
  }

  async function checkContentUpdates() {
    if (updateCheckingContent) return;
    updateCheckingContent = true;
    try {
      const params = new URLSearchParams({kind:contentKind, loader:contentLoader, version:contentVersion || server.version});
      const data = await api<{updates:ContentUpdate[]}>(`/content/updates?${params}`);
      contentUpdates = data.updates || [];
      selectedContentUpdates = new Set(contentUpdates.map(item => item.key));
      updateModalOpen = true;
      if (!contentUpdates.length) setNotice('Nenhuma atualização disponível para este tipo de conteúdo.');
    } catch(e) { fail(e, 'Não foi possível verificar atualizações.'); }
    finally { updateCheckingContent = false; }
  }
  function toggleContentUpdate(key:string) {
    const next = new Set(selectedContentUpdates);
    if (next.has(key)) next.delete(key); else next.add(key);
    selectedContentUpdates = next;
  }
  async function installSelectedContentUpdates() {
    if (!selectedContentUpdates.size || updateInstallingContent) return;
    updateInstallingContent = true;
    try {
      const selected = contentUpdates.filter(item => selectedContentUpdates.has(item.key));
      const data = await api<{message:string}>('/content/update', json({kind:contentKind, loader:contentLoader, version:contentVersion || server.version, selected}));
      updateModalOpen = false;
      setNotice(data.message || 'Atualizações instaladas.');
      await loadContent();
    } catch(e) { fail(e, 'Não foi possível instalar as atualizações.'); }
    finally { updateInstallingContent = false; }
  }

  async function loadContent() {
    try {
      const data = await api<{items:ContentItem[]}>(`/content?kind=${contentKind}`);
      content = data.items;
      selectedItems = new Set();
    } catch(e) {
      fail(e, 'Falha ao listar conteúdo.', [
        { label:'Tentar novamente', run:loadContent },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
  }

  async function loadWorlds() {
    if (worldsLoading) return;
    worldsLoading = true;
    try {
      const data = await api<WorldSummary[]>('/worlds');
      worlds = data;
    } catch(e) {
      fail(e, 'Falha ao listar mundos.', [{ label:'Tentar novamente', run:loadWorlds }]);
    } finally {
      worldsLoading = false;
    }
  }

  async function worldRequest(path:string, payload:unknown, message:string) {
    if (worldBusy) return;
    worldBusy = true;
    try {
      worlds = await api<WorldSummary[]>(path, json(payload));
      setNotice(message);
      worldAction = '';
      worldName = '';
      worldSeed = '';
      worldTarget = '';
      selectedWorld = '';
      await refresh();
    } catch(e) {
      fail(e, 'Não foi possível alterar os mundos.', [{ label:'Tentar novamente', run:()=>worldRequest(path, payload, message) }]);
    } finally {
      worldBusy = false;
    }
  }

  async function activateWorld(name:string) {
    await worldRequest('/worlds/activate', { name }, `Mundo ativo: ${name}.`);
  }

  async function deleteWorld(name:string) {
    if (!window.confirm(`Mover o mundo "${name}" para a lixeira?`)) return;
    await worldRequest('/worlds/delete', { name }, `Mundo "${name}" movido para a lixeira.`);
  }

  async function submitWorldAction() {
    const name = worldName.trim();
    const target = worldTarget.trim();
    if (!name || (worldAction !== 'create' && !target)) return;
    if (worldAction === 'create') {
      if (server.kind === 'terraria') {
        const sizes = ['small', 'medium', 'large'] as const;
        const difficulties = ['classic', 'expert', 'master', 'journey'] as const;
        terrariaWorldConfig = {
          ...terrariaWorldConfig,
          name,
          seed:worldSeed,
          size:sizes[terrariaWorldSize - 1] || 'medium',
          difficulty:difficulties[terrariaWorldDifficulty] || 'classic',
          world_path:`Worlds/${name}.wld`,
        };
        try {
          await api('/terraria/world-config', json(terrariaWorldConfig));
          worldAction = '';
          worldName = '';
          worldSeed = '';
          setNotice(`Configuração do mundo Terraria "${name}" salva. Inicie o servidor para gerar o mundo.`);
          await loadTerrariaWorlds();
          await refresh();
        } catch(e) {
          fail(e, 'Não foi possível salvar a configuração do mundo Terraria.');
        }
      } else {
        await worldRequest('/worlds/create', { name, seed:worldSeed, level_type:worldType }, `Mundo "${name}" criado e selecionado.`);
      }
    } else if (worldAction === 'duplicate') {
      await worldRequest('/worlds/duplicate', { source:selectedWorld, target }, `Mundo duplicado para "${target}".`);
    } else if (worldAction === 'rename') {
      await worldRequest('/worlds/rename', { source:selectedWorld, target }, `Mundo renomeado para "${target}".`);
    }
  }

  async function openWorldFolder(name:string) {
    try { await api('/worlds/open-folder', json({name})); setNotice(`Pasta do mundo "${name}" aberta.`); } catch(e) { fail(e, 'Não foi possível abrir a pasta do mundo.'); }
  }

  async function backupWorld(name:string) {
    if (!window.confirm(`Criar backup ZIP do mundo "${name}"?`)) return;
    try {
      const data = await api<{path:string; size:number}>('/worlds/backup', json({name}));
      setNotice(`Backup criado: ${data.path} (${formatBytes(data.size)}).`);
    } catch(e) { fail(e, 'Não foi possível criar o backup do mundo.'); }
  }

  async function importWorld(event:Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0]; input.value = '';
    if (!file) return;
    if (!file.name.toLowerCase().endsWith('.zip')) { setNotice('Escolha um arquivo .zip de mundo.'); return; }
    worldImporting = true;
    try {
      const params = new URLSearchParams({ filename:file.name });
      const response = await fetch(`/api/worlds/import?${params}`, { method:'POST', headers:{'Content-Type':'application/zip'}, body:file });
      const text = await response.text(); let data:any = {};
      try { data = text ? JSON.parse(text) : {}; } catch { /* erro textual abaixo */ }
      if (!response.ok) throw new Error(typeof data.error === 'string' ? data.error : (text || `Erro ${response.status}`));
      worlds = data as WorldSummary[];
      setNotice(`Mundo importado para ${server.server_dir}.`);
      await refresh();
    } catch(e) { fail(e, 'Não foi possível importar o mundo.', [{ label:'Escolher outro ZIP', run:()=>worldImportInput?.click() }]); }
    finally { worldImporting = false; }
  }

  async function cleanWorldTrash() {
    if (server.status !== 'offline') { setNotice('Pare o servidor antes de esvaziar a lixeira.'); return; }
    if (!window.confirm('Esvaziar a lixeira de mundos? Essa ação não pode ser desfeita.')) return;
    try { await api('/worlds/clean-trash', json({})); setNotice('Lixeira de mundos esvaziada.'); await loadWorlds(); } catch(e) { fail(e, 'Não foi possível esvaziar a lixeira.'); }
  }

  async function createServer() {
    loading = true;
    setupError = '';
    notice = '';
    try {
      server = await api<Server>('/server/create', json({
        server_name: setup.server_name,
        kind: setup.kind === 'terraria' ? 'terraria' : 'minecraft',
        version: setupVersion,
        loader: setup.loader,
        base_loader: setup.base_loader,
        server_dir: setup.server_dir,
        memory_limit_gb: setup.memory_limit_gb,
        terraria_executable: setup.kind === 'terraria' ? (terrariaExecutable.trim() || undefined) : undefined,
        use_steam: setup.kind === 'terraria' && useSteamTerraria,
      }));
      activeTab = 'overview';
      notice = setup.kind === 'terraria' ? 'Servidor Terraria instalado e pronto para iniciar.' : 'Servidor instalado. Aceite a EULA antes de iniciar.';
      await loadContent();
      await loadServers();
    } catch(e) {
      setupError = e instanceof Error ? e.message : 'Falha na instalação.';
      fail(setupError, 'Falha na instalação.', [
        { label:'Tentar novamente', run:createServer },
        { label:'Preparar Java', run:()=>ensureJava(setupVersion) },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
    loading = false;
  }

  async function acceptEula() {
    try {
      await api('/server/eula', {method:'POST'});
      notice = 'EULA aceita. Você já pode iniciar o servidor.';
      await refresh();
    } catch(e) {
      fail(e, 'Falha ao aceitar EULA.', [
        { label:'Tentar novamente', run:acceptEula },
      ]);
    }
  }

  async function loadShadowTunnel() {
    try {
      shadowTunnel = { ...shadowTunnel, ...(await api<Partial<ShadowTunnel>>('/shadowtunnel/status')) };
      shadowTunnelError = '';
    } catch(e) { shadowTunnelError = e instanceof Error ? e.message : 'Falha ao consultar o Shadow Tunnel.'; }
  }

  async function loadPlayit() {
    try {
      playit = await api<PlayitStatus>('/playit/status');
      if (playit.executable) playitExecutable = playit.executable;
      playitError = '';
    } catch(e) { playitError = e instanceof Error ? e.message : 'Falha ao consultar o Playit.'; }
  }

  async function playitAction(action:'start'|'stop') {
    playitLoading = true;
    playitError = '';
    try {
      playit = await api<PlayitStatus>(`/playit/${action}`, action === 'start'
        ? json({ executable: playitExecutable.trim() || undefined })
        : { method:'POST' });
    } catch(e) { playitError = e instanceof Error ? e.message : 'Falha ao controlar o Playit.'; }
    finally { playitLoading = false; }
  }

  async function shadowTunnelAction(action:'create'|'connect'|'disconnect') {
    shadowTunnelLoading = true;
    shadowTunnelError = '';
    try {
      const path = `/shadowtunnel/${action}`;
      shadowTunnel = { ...shadowTunnel, ...(await api<Partial<ShadowTunnel>>(path, json(shadowTunnel))) };
    } catch(e) { shadowTunnelError = e instanceof Error ? e.message : 'Falha na operação Shadow Tunnel.'; }
    finally { shadowTunnelLoading = false; }
  }

  async function saveConfig() {
    try {
      server = await api<Server>('/config', json({
        server_name: server.server_name,
        version: server.version,
        loader: server.loader,
        base_loader: server.base_loader,
        server_dir: server.server_dir,
        memory_limit_gb: server.memory_limit_gb,
        java_path: server.java_path,
      }));
      saved = true;
      setTimeout(()=>saved=false, 2200);
    } catch(e) {
      fail(e, 'Falha ao salvar.', [
        { label:'Tentar novamente', run:saveConfig },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
  }

  function normalizeTerrariaConfig(value:Partial<TerrariaWorldConfig>):TerrariaWorldConfig {
    return { ...terrariaWorldConfig, ...value,
      name: String(value.name ?? terrariaWorldConfig.name),
      size: (['small','medium','large'].includes(String(value.size)) ? value.size : terrariaWorldConfig.size) as TerrariaWorldConfig['size'],
      difficulty: (['classic','expert','master','journey'].includes(String(value.difficulty)) ? value.difficulty : terrariaWorldConfig.difficulty) as TerrariaWorldConfig['difficulty'],
      max_players: Number(value.max_players ?? terrariaWorldConfig.max_players), port: Number(value.port ?? terrariaWorldConfig.port),
      upnp: Boolean(value.upnp ?? terrariaWorldConfig.upnp), secure: Boolean(value.secure ?? terrariaWorldConfig.secure),
    };
  }

  async function loadTerrariaWorldConfig(force = false) {
    if (server.kind !== 'terraria' || terrariaConfigLoading || (terrariaConfigLoaded && !force)) return;
    terrariaConfigLoading = true;
    try {
      const data = await api<TerrariaWorldConfig | {config?:Partial<TerrariaWorldConfig>}>('/terraria/world-config');
      const payload = ('config' in data ? (data.config || {}) : data) as Partial<TerrariaWorldConfig>;
      terrariaWorldConfig = normalizeTerrariaConfig(payload);
      terrariaConfigLoaded = true;
    } catch(e) { fail(e, 'Não foi possível carregar a configuração do mundo Terraria.'); }
    finally { terrariaConfigLoading = false; }
  }

  async function loadTerrariaWorlds() {
    if (server.kind !== 'terraria' || terrariaWorldsLoading) return;
    terrariaWorldsLoading = true;
    try {
      const data = await api<TerrariaWorld[] | {worlds?:TerrariaWorld[]}>('/terraria/worlds');
      terrariaWorlds = Array.isArray(data) ? data : (data.worlds || []);
    } catch(e) { fail(e, 'Não foi possível listar os mundos Terraria.'); }
    finally { terrariaWorldsLoading = false; }
  }

  async function saveTerrariaWorldConfig() {
    if (terrariaConfigSaving) return;
    terrariaConfigSaving = true;
    try {
      const data = await api<TerrariaWorldConfig | {config?:Partial<TerrariaWorldConfig>}>('/terraria/world-config', json(terrariaWorldConfig));
      const payload = ('config' in data ? (data.config || {}) : data) as Partial<TerrariaWorldConfig>;
      terrariaWorldConfig = normalizeTerrariaConfig(payload);
      terrariaConfigLoaded = true;
      setNotice('Configuração Terraria salva. Pare e inicie o servidor para aplicar as alterações.');
      await loadTerrariaWorlds();
    } catch(e) { fail(e, 'Não foi possível salvar a configuração do mundo Terraria.'); }
    finally { terrariaConfigSaving = false; }
  }

  async function toggleServer() {
    if (loading || server.installing || server.status === 'stopping') return;
    if (server.external_console) {
      if (server.status === 'online') {
        notice = 'O Terraria está aberto na janela real do Windows. Feche essa janela para encerrar o servidor.';
      } else {
        await openTerrariaBatch();
      }
      return;
    }
    loading = true;
    try {
      server = await api<Server>(
        server.status==='online' ? '/server/stop' : '/server/start',
        {method:'POST'}
      );
    } catch(e) {
      fail(e, 'Falha ao controlar servidor.', [
        { label:'Tentar novamente', run:toggleServer },
        { label:'Preparar Java', run:()=>ensureJava(server.version) },
        { label:'Abrir pasta', run:openServerFolder },
        { label:'Usar outra porta', run:useNextPort },
      ]);
    }
    loading = false;
  }
  async function restartServer() {
    if (loading || server.installing || server.status !== 'online') return;
    loading = true;
    try {
      server = await api<Server>('/server/stop', {method:'POST'});
      setNotice('Servidor reiniciando: aguardando o encerramento seguro…');
      for (let attempt = 0; attempt < 80; attempt++) {
        await new Promise(resolve => setTimeout(resolve, 500));
        const state = await api<Server>('/state');
        server = state;
        if (state.status === 'offline') break;
      }
      if (server.status !== 'offline') throw new Error('O servidor não encerrou dentro do tempo esperado.');
      server = await api<Server>('/server/start', {method:'POST'});
      setNotice('Servidor reiniciado com segurança.');
    } catch(e) {
      fail(e, 'Falha ao reiniciar o servidor.', [
        { label:'Tentar novamente', run:restartServer },
        { label:'Abrir console', run:()=>{ activeTab='overview'; } },
      ]);
    } finally { loading = false; }
  }

  async function sendCommand() {
    if (server.external_console) {
      notice = 'O Terraria Windows está usando o console real. Digite o comando na janela cmd aberta pelo servidor.';
      return;
    }
    const trimmed = command.trim();
    if (server.kind === 'terraria' && !trimmed) {
      try { await api('/command', json({command:''})); command = ''; await refresh(); }
      catch(e) { fail(e, 'Console indisponível.', [{ label:'Tentar novamente', run:sendCommand }]); }
      return;
    }
    if(!trimmed) return;
    try {
      await api('/command', json({command:trimmed}));
      commandHistory = [trimmed, ...commandHistory.filter(item => item !== trimmed)].slice(0, 100);
      localStorage.setItem(`shadowpainel-commands:${server.server_dir}`, JSON.stringify(commandHistory));
      commandHistoryIndex = -1;
      command='';
      await refresh();
    } catch(e) {
      fail(e, 'Console indisponível.', [
        { label:'Tentar novamente', run:sendCommand },
      ]);
    }
  }

  function loadCommandHistory() {
    try {
      const stored = JSON.parse(localStorage.getItem(`shadowpainel-commands:${server.server_dir}`) || '[]');
      commandHistory = Array.isArray(stored) ? stored.filter((item): item is string => typeof item === 'string') : [];
    } catch { commandHistory = []; }
    commandHistoryIndex = -1;
  }

  function handleCommandKey(event:KeyboardEvent) {
    if (event.key === 'Enter') { event.preventDefault(); sendCommand(); return; }
    if (event.key === 'ArrowUp') {
      event.preventDefault();
      commandHistoryIndex = Math.min(commandHistoryIndex + 1, commandHistory.length - 1);
      command = commandHistory[commandHistoryIndex] || command;
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      commandHistoryIndex = Math.max(commandHistoryIndex - 1, -1);
      command = commandHistoryIndex < 0 ? '' : commandHistory[commandHistoryIndex];
    } else if (event.key === 'Tab') {
      const match = commandSuggestions.find(item => item.startsWith(command.trim().toLowerCase()));
      if (match) { event.preventDefault(); command = match; }
    }
  }

  $: if (activeTab === 'config') loadServerProperties();
  $: if (activeTab === 'manage' && !serverFiles.length && !fileLoading) loadServerFiles();

  async function loadServerProperties() {
    let ok = false;
    try {
      loadingProps = true;
      const data = await api<ServerProperties>('/server/properties');
      if (data) props = { ...props, ...data };
      ok = true;
    } catch (e) {
      console.error('Falha ao carregar server.properties', e);
    } finally {
      loadingProps = false;
    }
    return ok;
  }

  async function saveServerProperties() {
    try {
      loadingProps = true;
      await api('/server/properties', json(props));
      savedProps = true;
      setTimeout(() => savedProps = false, 2200);
    } catch(e) {
      fail(e, 'Falha ao salvar server.properties.', [
        { label:'Tentar novamente', run:saveServerProperties },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    } finally {
      loadingProps = false;
    }
  }

  function clearCatalogSelection() {
    catalogSelected = new Set();
    catalogSources = {};
  }

  async function installBatch() {
    if (catalogSelected.size === 0) return;
    installingBatch = true;
    notice = '';
    noticeActions = [];
    let success = 0;
    let errors: string[] = [];
    const selected = Array.from(catalogSelected);

    for (const projectId of selected) {
      try {
        const version = contentVersion || server.version;
        const versionId = selectedModVersions[projectId] || undefined;
        const source = catalogSources[projectId] || contentSource;
        await api('/content/install', json({
          project_id: projectId, kind: contentKind, loader: contentLoader, version,
          version_id: versionId, source,
        }));
        success++;
      } catch (e) {
        errors.push(`${projectId}: ${e instanceof Error ? e.message : 'erro'}`);
      }
    }

    installingBatch = false;
    if (errors.length > 0) {
      const failed = new Set(selected.filter(id => errors.some(error => error.startsWith(`${id}:`))));
      catalogSelected = failed;
      catalogSources = Object.fromEntries(Object.entries(catalogSources).filter(([id]) => failed.has(id)));
      setNotice(`${success} instalado(s). ${errors.length} falhou(aram): ${errors.join(', ')}`);
    } else {
      clearCatalogSelection();
      setNotice(`${success} mod(s) instalado(s) com sucesso!`);
    }
    await loadContent();
    await runCatalogSearch();
  }

  function openContentDelete() {
    if (selectedItems.size > 0) contentDeleteOpen = true;
  }

  async function deleteSelectedContent() {
    if (selectedItems.size === 0) return;
    deletingContent = true;
    try {
      const result = await api<{ok:boolean; deleted?:string[]; errors?:string[]; undo_token?:string}>('/content/delete', json({
        kind: contentKind,
        filenames: Array.from(selectedItems)
      }));
      if (result.ok) {
        setNotice(`${result.deleted?.length || 0} arquivo(s) movido(s) para a lixeira.`);
        if (result.undo_token) rememberUndo(result.undo_token, 'Remoção de conteúdo', 'content');
      } else {
        fail(`Erros: ${result.errors?.join(', ')}`, 'Falha ao excluir conteúdo.');
      }
      contentDeleteOpen = false;
      await loadContent();
    } catch(e) {
      fail(e, 'Falha ao excluir.');
    }
    deletingContent = false;
  }

  function toggleSelection(filename: string) {
    const next = new Set(selectedItems);
    if (next.has(filename)) next.delete(filename);
    else next.add(filename);
    selectedItems = next;
  }

  function selectAll() {
    if (selectedItems.size === content.length) {
      selectedItems = new Set();
      return;
    }
    selectedItems = new Set(content.map(c => c.filename));
  }

  function closeCatalog() {
    if (installingBatch) return;
    catalogOpen = false;
    catalogDetail = null;
    modVersions = [];
    clearCatalogSelection();
  }

  async function openCatalog() {
    if (contentSource === 'curseforge' && contentKind === 'datapacks') {
      notice = 'O CurseForge não possui catálogo de datapacks. Use o Modrinth.';
      return;
    }
    catalogOpen = true;
    catalogDetail = null;
    clearCatalogSelection();
    selectedModVersions = {};
    catalogOffset = 0;
    catalogHasMore = true;
    await runCatalogSearch();
  }
  async function runCatalogSearch(loadMore = false) {
    if (loadMore && (catalogLoading || catalogLoadingMore || !catalogHasMore)) return;
    if (!loadMore) {
      catalogRequest += 1;
      catalogLoading = true;
      catalogOffset = 0;
      catalogHasMore = true;
    } else {
      catalogLoadingMore = true;
    }
    const requestId = catalogRequest;
    catalogError = '';
    try {
      const version = contentVersion || server.version;
      const data = await api<{hits:ContentResult[]}>('/content/search', json({
        query: catalogQuery,
        kind: contentKind,
        loader: contentLoader,
        version,
        category: catalogCategory,
        source: contentSource,
        offset: catalogOffset,
        limit: 12
      }));
      if (requestId !== catalogRequest) return;
      const hits = data.hits || [];
      results = loadMore ? [...results, ...hits] : hits;
      catalogOffset += hits.length;
      catalogHasMore = hits.length === 12;
    } catch (e) {
      if (requestId === catalogRequest) {
        catalogError = e instanceof Error ? e.message : 'Falha na busca.';
      }
    }
    if (requestId === catalogRequest) {
      catalogLoading = false;
      catalogLoadingMore = false;
    }
  }
  function observeCatalog(node:HTMLDivElement) {
    catalogSentinel = node;
    catalogObserver?.disconnect();
    catalogObserver = new IntersectionObserver(entries => {
      if (entries[0]?.isIntersecting) runCatalogSearch(true);
    }, {root: catalogScroll, rootMargin:'260px'});
    catalogObserver.observe(node);
    return { destroy() { catalogObserver?.disconnect(); } };
  }
  function pickCategory(kind:'mods'|'plugins'|'datapacks') {
    contentKind = kind;
    contentFilter = '';
    loadContent();
    if (catalogOpen) runCatalogSearch();
  }

  async function loadModVersions(projectId: string, source = contentSource) {
    const requestId = ++modVersionsRequest;
    modVersions = [];
    selectedModVersion = '';
    if (!projectId) return;
    try {
      const version = contentVersion || server.version;
      const params = new URLSearchParams({
        query: projectId, kind: contentKind, loader: contentLoader,
        version, source,
      });
      const data = await api<ModVersion[]>(`/content/versions?${params}`);
      if (requestId !== modVersionsRequest) return;
      modVersions = data;
      if (modVersions.length > 0) {
        selectedModVersion = selectedModVersions[projectId] || modVersions[0].id;
        selectedModVersions = {...selectedModVersions, [projectId]:selectedModVersion};
      }
    } catch (e) {
      if (requestId === modVersionsRequest) console.error(e);
    }
  }

  function isInstalled(projectId: string) {
    return results.some(item => item.project_id === projectId && item.installed === true);
  }

  function toggleCatalogSelection(item: ContentResult) {
    if (isInstalled(item.project_id)) return;
    const next = new Set(catalogSelected);
    const sources = { ...catalogSources };
    const source = item.source || contentSource;
    if (next.has(item.project_id)) {
      next.delete(item.project_id);
      delete sources[item.project_id];
    } else {
      next.add(item.project_id);
      sources[item.project_id] = source;
      if (!selectedModVersions[item.project_id]) loadModVersions(item.project_id, source);
    }
    catalogSelected = next;
    catalogSources = sources;
  }

  async function openCatalogDetail(item: ContentResult) {
    catalogDetail = item;
    await loadModVersions(item.project_id, item.source || contentSource);
  }

  function closeCatalogDetail() {
    catalogDetail = null;
    modVersions = [];
    selectedModVersion = '';
  }

  function openDelete() {
    deleteOpen = true;
    deleteStep = 1;
    deleteName = '';
    deleteAck = false;
  }
  function closeDelete() {
    if (deleting) return;
    deleteOpen = false;
  }
  async function confirmDelete() {
    deleting = true;
    try {
      server = await api<Server>('/server/delete', json({
        confirm_name: deleteName.trim(),
      }));
      deleteOpen = false;
      openSetup(true);
      notice = 'Servidor excluído. Crie uma nova instalação.';
      await loadServers();
    } catch (e) {
      notice = e instanceof Error ? e.message : 'Falha ao excluir servidor.';
    }
    deleting = false;
  }

  async function checkE4all() {
    checkingE4 = true;
    try {
      e4status = await api<E4allStatus>('/e4all/status', json({ minecraft_dir: server.e4all.minecraft_dir }));
    } catch(e) {
      fail(e, 'Não foi possível verificar o e4all.');
    }
    checkingE4 = false;
  }
  async function loadE4allFromFile() {
    try {
      server.e4all = await api<E4allConfig>('/e4all/load', json({ minecraft_dir: server.e4all.minecraft_dir }));
      await checkE4all();
      saved = true; setTimeout(()=>saved=false, 2200);
    } catch(e) {
      fail(e, 'Falha ao ler o e4all.toml.', [
        { label:'Tentar novamente', run:loadE4allFromFile },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
  }
  async function saveE4all() {
    notice = '';
    try {
      server = await api<Server>('/e4all/config', json(server.e4all));
      await checkE4all();
      await loadE4allLink();
      saved = true; setTimeout(()=>saved=false, 2200);
    } catch(e) {
      fail(e, 'Falha ao salvar e4all', [
        { label:'Tentar novamente', run:saveE4all },
      ]);
    }
  }
  function resetE4allDefaults() {
    server.e4all = { minecraft_dir: server.e4all.minecraft_dir, ...E4_DEFAULTS };
  }

  async function loadE4allLink() {
    if (e4allLinkLoading) return;
    e4allLinkLoading = true;
    try {
      const data = await api<E4allLinkView>('/e4all/link', json({ minecraft_dir: server.e4all.minecraft_dir }));
      e4allLink = data.link || '';
      e4allLinkSource = data.source || '';
      e4allActive = data.active;
      e4allCheckedAt = data.checked_at;
      e4allQrSvg = data.qr_svg || '';
    } catch {
      e4allActive = false;
    }
    e4allLinkLoading = false;
  }

  async function copyE4allLink() {
    if (!resolvedE4allLink) return;
    try {
      if (!navigator.clipboard?.writeText) throw new Error('clipboard indisponível');
      await navigator.clipboard.writeText(resolvedE4allLink);
    } catch {
      const area = document.createElement('textarea');
      area.value = resolvedE4allLink;
      document.body.appendChild(area);
      area.select();
      document.execCommand('copy');
      area.remove();
    }
    notice = 'Link do e4all copiado. Envie para os jogadores.';
  }

  async function scanLaunchers() {
    scanningLaunchers = true;
    try {
      launcherCandidates = await api<LauncherCandidate[]>('/e4all/scan');
      if (launcherCandidates.length === 0) notice = 'Nenhum launcher encontrado automaticamente.';
    } catch(e) {
      fail(e, 'Falha ao procurar launchers.', [
        { label:'Tentar novamente', run:scanLaunchers },
      ]);
    } finally {
      scanningLaunchers = false;
    }
  }

  function pickLauncherPath(path: string) {
    server.e4all.minecraft_dir = path;
    checkE4all();
    loadE4allLink();
  }

  async function checkCurseForge() {
    if (cfChecking) return;
    cfChecking = true;
    try {
      cfStatus = await api<CurseForgeStatus>('/curseforge/status');
    } catch(e) {
      cfStatus = {
        mode: server.curseforge_mode,
        configured: server.curseforge_configured,
        ok: false,
        message: e instanceof Error ? e.message : 'CurseForge indisponível.',
      };
    }
    cfChecking = false;
  }

  async function saveCurseForgeKey(clear = false) {
    cfSaving = true;
    try {
      const key = clear ? '' : cfKey.trim();
      server = await api<Server>('/curseforge/config', json({ api_key: key }));
      cfKey = '';
      cfStatus = null;
      await checkCurseForge();
      notice = key
        ? 'Chave do CurseForge validada e salva.'
        : 'CurseForge configurado para usar o proxy público.';
    } catch(e) {
      notice = e instanceof Error ? e.message : 'Falha ao salvar a chave do CurseForge.';
    }
    cfSaving = false;
  }

  async function loadBackups(force = false) {
    if (backupsLoading || (!force && backupsLoaded)) return;
    backupsLoading = true;
    try {
      const data = await api<{items:BackupItem[]}>('/backups');
      backups = data.items || [];
      backupsLoaded = true;
    } catch(e) {
      fail(e, 'Falha ao listar backups.', [
        { label:'Tentar novamente', run:()=>loadBackups(true) },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
      backupsLoaded = true;
    }
    backupsLoading = false;
  }

  async function createBackup() {
    backupCreating = true;
    try {
      const data = await api<{items:BackupItem[]; name:string}>('/backups/create', json({ name: backupName.trim() || null }));
      backups = data.items || [];
      backupName = '';
      notice = `Backup ${data.name} criado.`;
    } catch(e) {
      fail(e, 'Falha ao criar backup.', [
        { label:'Tentar novamente', run:createBackup },
        { label:'Abrir pasta', run:openServerFolder },
      ]);
    }
    backupCreating = false;
  }

  async function confirmDeleteBackup(name: string) {
    try {
      const result = await api<{undo_token?:string}>('/backups/delete', json({ name }));
      backupPendingDelete = '';
      backups = backups.filter(item => item.name !== name);
      setNotice('Backup movido para a lixeira.');
      if (result.undo_token) rememberUndo(result.undo_token, `Exclusão de ${name}`, 'backup');
    } catch(e) {
      fail(e, 'Falha ao excluir backup.');
    }
  }

  function downloadBackup(name: string) {
    const anchor = document.createElement('a');
    anchor.href = `/api/backups/download?name=${encodeURIComponent(name)}`;
    anchor.download = name;
    anchor.click();
  }

  function setContentSource(source:'modrinth'|'curseforge') {
    contentSource = source;
    catalogCategory = 'all';
    results = [];
    clearCatalogSelection();
    closeCatalogDetail();
    if (catalogOpen) runCatalogSearch();
  }

  async function searchModpacks() {
    const requestId = ++modpackRequest;
    modpackLoading = true;
    modpackError = '';
    modpackSelected = null;
    modpackVersions = [];
    modpackVersion = '';
    try {
      const data = await api<{hits:ContentResult[]}>('/modpacks/search', json({
        query: modpackQuery,
        source: modpackSource,
        version: modpackVersionFilter,
        loader: modpackLoaderFilter,
        limit: 24,
      }));
      if (requestId !== modpackRequest) return;
      modpackResults = data.hits || [];
    } catch(e) {
      if (requestId !== modpackRequest) return;
      modpackError = e instanceof Error ? e.message : 'Falha ao buscar modpacks.';
      modpackResults = [];
    }
    modpackLoading = false;
  }

  function setModpackSource(source:'modrinth'|'curseforge') {
    modpackSource = source;
    modpackResults = [];
    modpackSelected = null;
    modpackVersions = [];
    modpackVersion = '';
    searchModpacks();
  }

  async function openModpack(item:ContentResult) {
    const requestId = ++modpackVersionRequest;
    modpackSelected = item;
    modpackVersions = [];
    modpackVersionsLoading = true;
    modpackVersion = '';
    try {
      const params = new URLSearchParams({
        project_id: item.project_id,
        source: item.source || modpackSource,
        version: modpackVersionFilter,
        loader: modpackLoaderFilter,
      });
      const versions = await api<ModVersion[]>(`/modpacks/versions?${params}`);
      if (requestId !== modpackVersionRequest) return;
      modpackVersions = versions;
      modpackVersion = versions[0]?.id || '';
    } catch(e) {
      if (requestId !== modpackVersionRequest) return;
      notice = e instanceof Error ? e.message : 'Falha ao listar versões do modpack.';
    }
    modpackVersionsLoading = false;
  }

  async function installModpack() {
    if (!modpackSelected) return;
    if (!setup.server_name.trim() || !setup.server_dir.trim()) {
      setupError = 'Informe o nome e a pasta do servidor antes de instalar o modpack.';
      notice = setupError;
      return;
    }
    modpackInstalling = true;
    setupError = '';
    notice = '';
    try {
      server = await api<Server>('/modpacks/install', json({
        source: modpackSelected.source || modpackSource,
        project_id: modpackSelected.project_id,
        version_id: modpackVersion || undefined,
        server_name: setup.server_name,
        server_dir: setup.server_dir,
        memory_limit_gb: setup.memory_limit_gb,
        accept_eula: modpackAcceptEula,
      }));
      contentVersion = server.version || contentVersion;
      contentLoader = server.loader || contentLoader;
      activeTab = 'overview';
      notice = modpackAcceptEula
        ? 'Modpack instalado e EULA aceita. Você já pode iniciar o servidor.'
        : 'Modpack instalado. Aceite o EULA antes de iniciar.';
      await loadServers();
      await loadContent();
    } catch(e) {
      setupError = e instanceof Error ? e.message : 'Falha ao instalar o modpack.';
      notice = setupError;
    }
    modpackInstalling = false;
  }

  async function loadTerrariaVersions() {
    try { terrariaVersions = await api<TerrariaVersion[]>('/terraria/versions');
      if (setup.kind === 'terraria' && (!setupVersion || setupVersion === '1.4.6.1')) setupVersion = terrariaVersions[0]?.id || setupVersion; }
    catch(e) { fail(e, 'Não foi possível carregar as versões Terraria.'); }
  }

  async function scanTerrariaLaunchers() {
    scanningLaunchers = true;
    try {
      launcherCandidates = await api<LauncherCandidate[]>('/terraria/scan');
      if (!terrariaExecutable && launcherCandidates[0]) terrariaExecutable = launcherCandidates[0].path;
      if (!launcherCandidates.length) notice = 'Nenhum executável Terraria encontrado na Steam; o instalador oficial será usado.';
    } catch(e) { fail(e, 'Falha ao procurar o executável Terraria.'); }
    finally { scanningLaunchers = false; }
  }

  function selectSetupPlatform(platform:'minecraft'|'terraria') {
    setup.kind = platform;
    setupMode = 'manual';
    if (platform === 'terraria') {
      if (!terrariaVersions.length) void loadTerrariaVersions();
      setupVersion = terrariaVersions[0]?.id || '1.4.6.1';
      setup.loader = 'terraria-vanilla';
      setup.base_loader = '';
      void scanTerrariaLaunchers();
      void detectTerrariaSteam();
    } else {
      setupVersion = server.version || versions[0]?.id || '';
      setup.loader = 'vanilla';
    }
  }

  function setSetupMode(mode:'manual'|'modpack'|'bedrock') {
    setupMode = mode;
    if (mode === 'bedrock') setup.kind = 'minecraft';
    else if (setup.kind !== 'terraria') setup.kind = 'minecraft';
    if (mode === 'modpack' && modpackResults.length === 0 && !modpackLoading) {
      searchModpacks();
    }
  }

  function formatBytes(n:number) {
    if (n >= 1024*1024*1024) return `${(n/1024/1024/1024).toFixed(1)} GB`;
    return n < 1024*1024
      ? `${Math.max(1,Math.round(n/1024))} KB`
      : `${(n/1024/1024).toFixed(1)} MB`;
  }
  function uptime(n:number) {
    const h=Math.floor(n/3600).toString().padStart(2,'0'),
          m=Math.floor(n%3600/60).toString().padStart(2,'0'),
          s=Math.floor(n%60).toString().padStart(2,'0');
    return `${h}:${m}:${s}`;
  }

  $: if (activeTab === 'content') loadContent();
  $: if (contentKind || contentVersion || contentLoader || contentSource) {
    results = [];
    closeCatalogDetail();
    clearCatalogSelection();
  }
  $: if (activeTab === 'config' && configSection === 'e4all' && !e4status && server.e4all.use_e4all) checkE4all();
  $: if (activeTab === 'config' && configSection === 'integrations' && !cfStatus && !cfChecking) checkCurseForge();
  $: if (activeTab === 'config' && configSection === 'integrations' && !shadowTunnel.status) loadShadowTunnel();
  $: if (activeTab === 'config' && configSection === 'integrations' && !playit.message && !playitLoading) loadPlayit();
  $: if (activeTab === 'config' && configSection === 'backups' && !backupsLoaded && !backupsLoading) loadBackups();
  $: if (activeTab === 'config' && configSection === 'properties') loadWhitelist();
  $: if (server.kind !== 'terraria' && configSection === 'terraria') configSection = 'server';
  $: if (activeTab === 'config' && configSection === 'terraria' && server.kind === 'terraria') { loadTerrariaWorldConfig(); loadTerrariaWorlds(); }
  $: if (activeTab === 'config' && configSection === 'updates' && !updateInfo && !updateChecking) checkUpdates();
  $: if (activeTab === 'overview' && booted && server.e4all.use_e4all) loadE4allLink();
  $: if (activeTab === 'config' && configSection === 'e4all' && server.e4all.use_e4all) loadE4allLink();
  $: lastFriendlyLog = (() => {
    for (let index = server.logs.length - 1; index >= 0; index--) {
      const friendly = humanizeLog(server.logs[index].text);
      if (friendly) return friendly;
    }
    return '';
  })();

  onMount(() => {
    refresh();
    loadCommandHistory();
    loadServers();
    loadVersions();
    loadServerTypes();
    const timer = setInterval(() => { refresh(); loadServers(); }, 3000);
    const e4Timer = setInterval(() => { if (server.e4all.use_e4all && (activeTab === 'overview' || (activeTab === 'config' && configSection === 'e4all'))) loadE4allLink(); }, 10000);
    const updateTimer = setTimeout(async () => {
      if (updateInfo || !navigator.onLine) return;
      const lastCheck = Number(localStorage.getItem('shadowpainel-update-check') || 0);
      if (Date.now() - lastCheck < 6 * 60 * 60 * 1000) return;
      const info = await checkUpdates();
      if (info) localStorage.setItem('shadowpainel-update-check', String(Date.now()));
      if (info?.available) {
        setNotice(`Atualização ${info.latest_version} disponível.`, [
          { label:'Ver atualização', run:()=>{ activeTab='config'; configSection='updates'; } },
        ]);
      }
    }, 3500);
    return ()=>{ clearInterval(timer); clearInterval(e4Timer); clearTimeout(updateTimer); catalogObserver?.disconnect(); };
  });
</script>

<div class="shell">
  <aside class="sidebar">
    <div class="brand">
      <div class="mark"><img src="/shadowpainel.png" alt="" /></div>
      <div><strong>Shadow<span>Painel</span></strong><small>{server.kind === 'terraria' ? 'SEU SERVIDOR TERRARIA' : 'SEU SERVIDOR MINECRAFT'}</small></div>
    </div>
    <div class="workspace">
      <div class="server-avatar">☾</div>
      <div class="workspace-picker">
        <small class="workspace-caption">SERVIDOR SELECIONADO</small>
        <button class="active-server-display" on:click={()=>activeTab='servers'}>
          <span class="server-cover">{server.kind === 'bedrock' ? '◆' : '◇'}</span>
          <span><b>{server.server_name}</b><small>{server.kind === 'bedrock' ? 'Bedrock' : 'Java'} · {server.version || 'sem versão'}</small></span>
          <span>›</span>
        </button>
        <small>{serverProfiles.length} servidor(es) · clique para trocar</small>
      </div>
      <button class="dots" title="Atualizar lista" on:click={loadServers}>↻</button>
    </div>
    <nav>
      <div class="nav-label settings-label">MEUS SERVIDORES</div>
      <button class:active={activeTab==='servers'} on:click={()=>{activeTab='servers';loadServers();}}>
        <span class="nav-icon">▣</span>Meus servidores
      </button>
      <div class="nav-label settings-label">GERENCIAR</div>
      <button class:active={activeTab==='overview'} on:click={()=>activeTab='overview'}>
        <span class="nav-icon">◈</span>Visão geral
      </button>
      <button class:active={activeTab==='content'} on:click={()=>activeTab='content'}>
        <span class="nav-icon">▦</span>Mods e complementos
      </button>
      <button class:active={activeTab==='manage'} on:click={()=>{activeTab='manage';loadServerFiles();}}>
        <span class="nav-icon">▤</span>Gerenciar
      </button>
      <button class:active={activeTab==='worlds'} on:click={()=>{activeTab='worlds';loadWorlds();}}>
        <span class="nav-icon icon-world"></span>Mundos
      </button>
      <button class:active={activeTab==='setup'} on:click={()=>openSetup(true)}>
        <span class="nav-icon">＋</span>Criar servidor
      </button>
      <div class="nav-label settings-label">OUTRAS OPÇÕES</div>
      <button class:active={activeTab==='config'} on:click={()=>activeTab='config'}>
        <span class="nav-icon">⚙</span>Configurações
      </button>
    </nav>
    <div class="sidebar-footer">
      <div class="secure">
        <span>●</span>
        <div><b>Execução local</b><small>Seus dados ficam no PC</small></div>
      </div>
      <div class="user">
        <div class="avatar">NP</div>
        <div><b>Administrador</b><small>ShadowPainel v{APP_VERSION}</small></div>
      </div>
    </div>
  </aside>

  <main class="main">
    <header>
      <div>
        <div class="breadcrumb">MEUS SERVIDORES <span>/</span> {server.server_name}</div>
        <h1>
          {activeTab==='servers' ? 'Meus servidores'
           : activeTab==='content' ? 'Mods e complementos'
           : activeTab==='manage' ? 'Gerenciar arquivos'
           : activeTab==='worlds' ? 'Mundos'
           : activeTab==='config' ? 'Configurações'
           : activeTab==='setup' ? 'Criar servidor'
           : 'Olá!'} <span class="wave">✦</span>
        </h1>
        <p>
          {activeTab==='servers'
            ? 'Escolha um servidor para jogar, administrar ou iniciar.'
            : activeTab==='content'
              ? 'Instale mods, plugins e datapacks sem abrir pastas complicadas.'
              : activeTab==='manage'
                ? 'Abra, navegue e edite arquivos do servidor com realce de sintaxe.'
              : activeTab==='worlds'
              ? 'Crie, organize e faça backup dos seus mundos.'
              : activeTab==='config'
              ? 'Ajuste o servidor com explicações simples em cada opção.'
              : activeTab==='setup'
                ? 'Vamos configurar seu servidor passo a passo.'
                : 'Tudo o que você precisa para jogar com seus amigos.'}
        </p>
      </div>
      <div class="header-actions">
        <button class="icon-button" title="Atualizar estado" on:click={async()=>{await refresh(); await loadServers();}}>↻</button>
        <button class="help" on:click={()=>helpOpen=true}>? <span>Ajuda</span></button>
      </div>
    </header>

    {#if notice}
      <div class="notice">
        <span>{notice}</span>
        {#if noticeActions.length > 0}
          <div class="notice-actions">
            {#each noticeActions as action}
              <button on:click={action.run}>{action.label}</button>
            {/each}
          </div>
        {/if}
        <button class="notice-close" title="Dispensar" on:click={dismissNotice}>✕</button>
      </div>
    {/if}
    {#if undoToken}
      <div class="undo-bar">
        <span>{undoLabel} pode ser desfeita.</span>
        <button on:click={undoLast}>DESFAZER</button>
        <button class="undo-close" title="Ignorar" on:click={()=>{undoToken='';undoLabel='';}}>✕</button>
      </div>
    {/if}
    {#if saved}<div class="notice success-notice">Configuração salva.</div>{/if}
    {#if server.transferring}
      <div class="install-banner"><div class="spinner"></div> Transferência de servidor em andamento.</div>
    {:else if server.installing}
      <div class="install-banner"><div class="spinner"></div> Instalação em andamento. Acompanhe os detalhes no console.</div>
    {/if}

    {#if activeTab==='servers'}
      <section class="server-browser settings-card">
        <div class="card-head">
          <div><h3>Seus servidores</h3><p>Escolha uma instalação como no menu multiplayer do Minecraft.</p></div>
          <button class="primary" on:click={()=>openSetup(true)}>＋ Novo servidor</button>
        </div>
        {#if serverProfiles.length === 0}
          <div class="empty">Nenhum servidor cadastrado. Crie sua primeira instalação para começar.</div>
        {:else}
          <div class="server-browser-list">
            {#each serverProfiles as profile}
              <div class="server-browser-card" class:active={profile.active}>
                <span class="server-browser-icon">{profile.kind === 'bedrock' ? '◆' : '◇'}</span>
                <span class="server-browser-copy"><b>{profile.server_name}</b><small>{profile.kind === 'terraria' ? 'Terraria' : profile.kind === 'bedrock' ? 'Minecraft Bedrock' : 'Minecraft Java'} · {profile.version || 'versão não definida'}</small><small class="server-path">{profile.server_dir}</small></span>
                <span class="server-browser-status"><em class:online={profile.status==='online'}>{profile.status==='online' ? 'ONLINE' : profile.status==='stopping' ? 'PARANDO' : profile.active ? 'SELECIONADO' : 'OFFLINE'}</em>{#if profile.active}<small>Servidor atual</small>{/if}</span>
                <span class="server-browser-actions">
                  {#if profile.active}
                    <button class="secondary" on:click={()=>activeTab='overview'}>ABRIR</button>
                  {:else if profile.status==='online'}
                    <button class="secondary" on:click={()=>{switchServer(profile.server_dir); activeTab='overview';}} disabled={switchingServer}>ABRIR</button>
                    <button class="secondary" on:click={()=>stopParallelServer(profile.server_dir)}>PARAR</button>
                  {:else if profile.status==='stopping'}
                    <button class="secondary" disabled>PARANDO…</button>
                  {:else}
                    <button class="primary" on:click={()=>startParallelServer(profile.server_dir)}>INICIAR</button>
                    <button class="secondary" on:click={()=>{switchServer(profile.server_dir); activeTab='overview';}} disabled={switchingServer}>ABRIR</button>
                  {/if}
                </span>
              </div>
            {/each}
          </div>
        {/if}
      </section>

    {:else if activeTab==='overview'}
      {#if !server.installed}
        <section class="settings-card setup-card">
          <div class="card-head">
            <div>
              <h3>Nenhum servidor instalado ainda</h3>
              <p>Crie um servidor para começar. Escolha a versão, o modloader e a pasta onde os arquivos serão baixados.</p>
            </div>
            <span class="mod-badge">PRIMEIROS PASSOS</span>
          </div>
          <button class="primary" on:click={()=>openSetup(false)}>
            ABRIR ASSISTENTE DE CRIAÇÃO <span>→</span>
          </button>
        </section>
      {:else}
        <div class="hero">
          <div class="hero-copy">
            <div class="eyebrow">
              <span class:online={server.status==='online'} class:stopping={server.status==='stopping'} class="status-dot"></span>
              {server.status==='online'?'PRONTO PARA JOGAR':server.status==='stopping'?'ENCERRANDO…':'SERVIDOR PARADO'}
            </div>
            <h2>{server.server_name}</h2>
            <p>{server.kind === 'terraria' ? 'Terraria' : 'Minecraft Java Edition'} · {server.version || 'sem versão instalada'} · {server.loader}</p>
          </div>
          <div class="orb"><div class="orb-inner">☾</div><i></i><i></i></div>

          <div class="hero-bottom">
            <div class="hero-actions">
              <button class="primary" on:click={toggleServer} disabled={loading || server.installing || server.status==='stopping' || (server.external_console && server.status==='online')}>
                {server.external_console ? (server.status==='online' ? 'TERRARIA ABERTO NO WINDOWS' : 'ABRIR START-SERVER.BAT') : (server.transferring ? 'TRANSFERINDO…' : server.installing ? 'CONFIGURANDO…' : loading ? 'AGUARDE…' : server.status==='online' ? 'PARAR SERVIDOR' : server.status==='stopping' ? 'ENCERRANDO…' : 'INICIAR SERVIDOR')} <span>→</span>
              </button>
              {#if server.status==='online' && !server.external_console}<button class="secondary" on:click={restartServer} disabled={loading || server.installing}>REINICIAR</button>{/if}
              {#if server.kind !== 'terraria'}
                {#if !server.eula_accepted}<button class="secondary" on:click={acceptEula}>ACEITAR TERMOS</button>{:else}<span class="eula-ok">✓ EULA aceita</span>{/if}
              {:else}<span class="eula-ok">✓ Sem EULA do Minecraft</span>{/if}
              <button class="secondary" on:click={()=>openSetup(true)}>＋ NOVO SERVIDOR</button>
              <button class="secondary danger-outline" on:click={openDelete}>REMOVER SERVIDOR</button>
            </div>
            <div class="hero-meta">
              <div><span>ENDEREÇO</span><b>{server.address}</b></div>
              <div class="divider"></div>
              <div><span>UPTIME</span><b>{uptime(server.uptime_seconds)}</b></div>
            </div>
          </div>
        </div>

        {#if resolvedE4allLink}
          <section class="e4all-overview">
            <div class="e4all-overview-copy">
              <span>LINK PÚBLICO DO E4ALL <em class:active={e4allActive}>{e4allStatusLabel}</em></span>
              <b>{resolvedE4allLink}</b>
              <small>Envie este endereço para os jogadores. Quem entra não precisa instalar o mod.</small>
            </div>
            <div class="e4all-overview-actions">
              <button class="primary" on:click={copyE4allLink}>COPIAR LINK <span>⧉</span></button>
              <button class="secondary" on:click={shareWhatsApp}>WHATSAPP</button>
              <button class="secondary" on:click={shareE4all}>COMPARTILHAR</button>
            </div>
          </section>
        {/if}

        <section class="metrics">
          <div class="metric">
            <div class="metric-icon blue">♙</div>
            <div><span>JOGADORES ONLINE</span><strong>{server.players}</strong></div>
          </div>
          <div class="metric">
            <div class="metric-icon purple">▣</div>
            <div><span>MEMÓRIA UTILIZADA</span>
              <strong>{server.memory_mb} <em>/ {server.memory_limit_gb*1024} MB</em></strong>
            </div>
          </div>
          <div class="metric">
            <div class="metric-icon green">◔</div>
            <div><span>USO DE CPU</span><strong>{server.cpu_percent.toFixed(1)}<em>%</em></strong></div>
          </div>
          <div class="metric">
            <div class="metric-icon orange">▤</div>
            <div><span>ESPAÇO DO SERVIDOR</span><strong>{formatBytes(server.server_size_bytes)}</strong></div>
          </div>
        </section>

        {#if metricHistory.length > 1}
          <section class="monitor-history settings-card">
            <div class="card-head"><div><h3>Histórico desta sessão</h3><p>RAM, CPU e jogadores coletados a cada atualização.</p></div><span class="mod-badge">{metricHistory.length} pontos</span></div>
            <div class="history-bars" aria-label="Histórico de uso">
              {#each metricHistory.slice(-30) as point}
                <div class="history-point" title={`${point.time} · RAM ${point.memory} MB · CPU ${point.cpu.toFixed(1)}% · ${point.players} jogador(es)`}>
                  <i style={`height:${Math.min(100, Math.max(4, point.cpu))}%`}></i>
                  <b style={`height:${Math.min(100, Math.max(4, point.memory / Math.max(1, server.memory_limit_gb * 1024) * 100))}%`}></b>
                </div>
              {/each}
            </div>
            <small class="history-legend"><span class="cpu-key"></span> CPU <span class="ram-key"></span> RAM · atualização automática</small>
          </section>
        {/if}

        {#if server.health?.items?.length}
          <section class="health-card level-{server.health.level}">
            <div class="health-head">
              <div>
                <span class="health-eyebrow">SAÚDE DO SERVIDOR</span>
                <h3><span class="health-dot level-{server.health.level}"></span>{healthText(server.health.level)}</h3>
              </div>
              <div class="health-actions">
                {#if server.kind !== 'terraria'}<button class="secondary" on:click={()=>ensureJava(server.version)} disabled={javaPreparing}>{javaPreparing ? 'PREPARANDO JAVA...' : 'PREPARAR JAVA'}</button>{/if}
                <button class="secondary" on:click={openServerFolder}>ABRIR PASTA</button>
                <button class="secondary" on:click={()=>{configSection='backups';activeTab='config';}}>BACKUPS</button>
              </div>
            </div>
            <div class="health-grid">
              {#each server.health.items as item (item.id)}
                <div class="health-item level-{item.level}">
                  <span class="health-dot level-{item.level}"></span>
                  <div><b>{item.label}</b><small>{item.detail}</small></div>
                </div>
              {/each}
            </div>
            {#if server.health.advice.length > 0}
              <div class="health-advice">
                <b>Próximo passo</b>
                <span>{server.health.advice[0]}</span>
              </div>
            {/if}
          </section>
        {/if}

        <div class="content-grid">
          <section class="console-card">
            <div class="card-head">
              <div><h3>Console do servidor</h3><p>{filteredLogs.length} linha(s) visível(is) · {server.logs.length} recebida(s) nesta sessão</p></div>
              <div class="console-tools">
                <select bind:value={logFilter} aria-label="Filtrar logs">
                  <option value="all">Todos</option>
                  <option value="player">Jogadores</option>
                  <option value="warning">Avisos</option>
                  <option value="error">Erros</option>
                </select>
                <input class="console-search" bind:value={consoleQuery} aria-label="Buscar no console" placeholder="Buscar…" />
                <button class="console-action" title="Copiar linhas visíveis" on:click={copyConsole}>⧉</button>
                <button class="console-action" title="Baixar linhas visíveis" on:click={downloadConsole}>↓</button>
                <button class="console-action" title="Limpar apenas esta visualização" on:click={clearConsoleView}>⌫</button>
                <button class="console-action" title="Ir para o fim" on:click={scrollConsoleToEnd}>⇣</button>
                <div class:paused={!consolePinned} class="live"><span></span> {consolePinned ? 'AO VIVO' : 'PAUSADO'}</div>
              </div>
            </div>
            {#if !consolePinned && newConsoleLines > 0}
              <button class="new-logs" on:click={scrollConsoleToEnd}>
                {newConsoleLines} nova(s) mensagem(ns) · voltar ao final ↓
              </button>
            {/if}
            {#if lastFriendlyLog}
              <div class="friendly-log"><span>✦</span><b>{lastFriendlyLog}</b></div>
            {/if}
            {#if server.external_console}
              <div class="friendly-log"><span>⌁</span><b>Modo externo do Windows: abra o start-server.bat. O ShadowPainel apenas monitora processo, RAM, CPU e estado do servidor.</b></div>
            {/if}
            <div class="friendly-log playit-callout"><span>↗</span><b>Jogue com amigos usando o Playit: instale o agente nesta mesma máquina, crie um túnel para a porta local {props.server_port || 25565} e compartilhe o endereço público. Seus amigos não precisam instalar o agente e você não precisa abrir portas no roteador.</b></div>
            <div class="console" bind:this={consoleEl} on:scroll={handleConsoleScroll}>
              {#each filteredLogs as log}
                <div class="log">
                  <span class="time">{log.time}</span>
                  <span class={log.kind}>{log.text}</span>
                </div>
                {/each}
              {#if filteredLogs.length === 0}
                <div class="console-empty">{consoleQuery ? 'Nenhuma linha corresponde à busca.' : 'Aguardando saída do servidor…'}</div>
              {/if}
            </div>
            {#if server.kind === 'terraria' && !server.external_console}
              <div class="command-presets" aria-label="Comandos rápidos do Terraria">
                {#each ['help','save','playing','dawn','noon','exit'] as preset}
                  <button on:click={() => sendQuickCommand(preset)}>{preset}</button>
                {/each}
              </div>
            {/if}
            <div class="command-line">
              <span>›</span>
              <input bind:value={command} on:keydown={handleCommandKey} list="command-suggestions" placeholder={server.external_console ? 'Use a janela cmd do Terraria' : 'Digite um comando...'} disabled={server.external_console}/>
              <datalist id="command-suggestions">
                {#each activeCommandSuggestions as suggestion}<option value={suggestion}></option>{/each}
              </datalist>
              <button on:click={sendCommand} disabled={server.external_console}>Enviar ↗</button>
            </div>
          </section>
          <section class="quick-card">
            <div class="card-head">
            <div><h3>O que você quer fazer?</h3><p>Atalhos para as tarefas mais comuns</p></div>
            </div>
            <button class="quick" on:click={toggleServer} disabled={loading || server.installing || server.status==='stopping' || (server.external_console && server.status==='online')}>
              <span class="q-icon">{server.external_console ? '▣' : server.status==='online'?'■':'▶'}</span>
              <div><b>{server.external_console ? (server.status==='online' ? 'Terraria aberto no Windows' : 'Abrir start-server.bat') : server.status==='online'?'Parar':server.status==='stopping'?'Parando':'Iniciar servidor'}</b>
                <small>{server.external_console ? 'Console real do Windows · monitoramento pelo painel' : server.transferring ? 'Transferência em andamento' : server.installing ? 'Instalação em andamento' : 'Controle seguro do processo Java'}</small></div>
              <span>›</span>
            </button>
            <button class="quick" on:click={()=>activeTab='content'}>
              <span class="q-icon">▦</span>
              <div><b>Adicionar mods e complementos</b><small>Mods, plugins e datapacks</small></div>
              <span>›</span>
            </button>
            <button class="quick" on:click={()=>activeTab='config'}>
              <span class="q-icon">⚙</span>
              <div><b>Ajustar configurações</b><small>Servidor, mundo, backups e conexões</small></div>
              <span>›</span>
            </button>
          </section>
        </div>
      {/if}

    {:else if activeTab==='content'}
      <section class="settings-card content-manager">
        <div class="card-head">
          <div>
            <h3>Conteúdo do servidor</h3>
            <p>{server.kind === 'terraria' && server.loader === 'terraria-tmodloader' ? 'Gerencie mods .tmod do tModLoader e abra a Steam Workshop para instalar novos mods.' : `Gerencie ${contentKind} como no Prism Launcher: veja o que está instalado e explore o catálogo por categoria.`}</p>
          </div>
          <div style="display:flex; gap:10px;">
            <button class="secondary" on:click={selectAll}>
              {selectedItems.size === content.length ? 'Desmarcar Todos' : 'Selecionar Todos'}
            </button>
            <button class="secondary" on:click={checkContentUpdates} disabled={updateCheckingContent}>{updateCheckingContent ? 'VERIFICANDO…' : 'VERIFICAR ATUALIZAÇÕES'}</button>
            <button class="secondary" on:click={()=>openContentFolder(contentKind)}>ABRIR PASTA</button>
            {#if server.kind === 'terraria' && server.loader === 'terraria-tmodloader'}
              <button class="secondary" on:click={()=>contentUploadInput?.click()} disabled={contentUploading}>{contentUploading ? 'ENVIANDO…' : '＋ ADICIONAR .TMOD'}</button>
              <input bind:this={contentUploadInput} type="file" accept=".tmod,.json,.txt" hidden on:change={uploadTerrariaMod} />
              <button class="primary" on:click={openCatalog}>ABRIR STEAM WORKSHOP ↗</button>
            {:else}
              <button class="primary" on:click={openCatalog}>
                ＋ Adicionar {contentKind === 'mods' ? 'mods' : contentKind === 'plugins' ? 'plugins' : 'datapacks'}
              </button>
            {/if}
          </div>
        </div>

        <div class="content-tabs">
          {#each ((server.kind === 'terraria' ? [['mods','Mods Terraria']] : [['mods','Mods'],['plugins','Plugins'],['datapacks','Datapacks']]) as [string,string][]) as item}
            <button class:active={contentKind===item[0]}
                    on:click={()=>pickCategory(item[0] as 'mods'|'plugins'|'datapacks')}>
              {item[1]}
              {#if contentKind===item[0] && content.length}
                <span class="tab-count">{content.length}</span>
              {/if}
            </button>
          {/each}
        </div>

        {#if server.kind !== 'terraria' || server.loader !== 'terraria-tmodloader'}
        <div class="source-switch">
          <button class:active={contentSource==='modrinth'} on:click={()=>setContentSource('modrinth')}>Modrinth</button>
          <button class:active={contentSource==='curseforge'} on:click={()=>setContentSource('curseforge')}>CurseForge</button>
          <span class="source-hint">
            {contentSource==='curseforge'
              ? (cfStatus?.message || 'Proxy público do CurseForge')
              : 'Catálogo oficial do Modrinth'}
          </span>
        </div>
        {#if contentSource==='curseforge' && contentKind==='datapacks'}
          <div class="inline-warning">O CurseForge não oferece datapacks. Troque para o Modrinth para gerenciar datapacks.</div>
        {/if}
          {:else}
          <div class="terraria-workshop-banner">
            <b>Steam Workshop do tModLoader</b>
            <span>Os mods são publicados e sincronizados pela Steam. Para servidor dedicado, envie o arquivo <code>.tmod</code> ou use um modpack com <code>install.txt</code> e <code>enabled.json</code>.</span>
            <button class="secondary" on:click={openTerrariaWorkshop}>ABRIR LOJA DE MODS</button>
            <div class="workshop-search-row">
              <input bind:value={workshopQuery} on:keydown={(event)=>event.key==='Enter' && searchTerrariaWorkshop()} placeholder="Pesquisar mods na Workshop…" aria-label="Pesquisar mods Terraria na Steam Workshop" />
              <button class="primary" on:click={searchTerrariaWorkshop} disabled={workshopLoading}>{workshopLoading ? 'PESQUISANDO…' : 'PESQUISAR'}</button>
              <button class="secondary" on:click={installTerrariaWorkshop} disabled={workshopInstalling || workshopSelected.size===0}>{workshopInstalling ? 'INSTALANDO…' : `INSTALAR SELECIONADOS (${workshopSelected.size})`}</button>
            </div>
            {#if workshopResults.length}
              <div class="workshop-results">
                {#each workshopResults as item (item.id)}
                  <label class="workshop-result" class:selected={workshopSelected.has(item.id)}>
                    <input type="checkbox" checked={workshopSelected.has(item.id)} on:change={(event)=>{ const next = new Set(workshopSelected); (event.currentTarget as HTMLInputElement).checked ? next.add(item.id) : next.delete(item.id); workshopSelected = next; }} />
                    {#if item.preview_url}<img src={item.preview_url} alt="" loading="lazy" />{/if}
                    <span><b>{item.title}</b><small>{item.description || 'Sem descrição disponível.'}</small><code>{item.id}</code></span>
                  </label>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        <div class="content-filters" class:terraria-hidden={server.kind === 'terraria'}>
          <label>
            Versão Minecraft
            <select bind:value={contentVersion}>
              {#each versions as version}<option value={version.id}>{version.id}</option>{/each}
            </select>
            <small class="selected-version">Compatível com: {contentVersion || '—'}</small>
          </label>
          <label>
            Modloader
            <select bind:value={contentLoader}>
              <option value="fabric">Fabric</option>
              <option value="forge">Forge</option>
              <option value="neoforge">NeoForge</option>
              <option value="quilt">Quilt</option>
              <option value="paper">Paper</option>
              <option value="purpur">Purpur</option>
              <option value="vanilla">Vanilla</option>
            </select>
          </label>
          <label>
            Categoria
            <select bind:value={contentKind} on:change={()=>loadContent()}>
              <option value="mods">Mods</option>
              <option value="plugins">Plugins</option>
              <option value="datapacks">Datapacks</option>
            </select>
          </label>
        </div>

        <div class="content-section-head">
          <h4>Instalados <span>{visibleContent.length}{contentFilter.trim() ? ` de ${content.length}` : ''}</span></h4>
          <input class="content-local-search" bind:value={contentFilter} placeholder="Pesquisar nos instalados..." aria-label="Pesquisar conteúdo instalado" />
        </div>
        {#if duplicateContent.length > 0}
          <div class="inline-warning">Possíveis duplicados detectados: {duplicateContent.map(item => item.title || item.filename).join(', ')}. Remova versões repetidas antes de atualizar.</div>
        {/if}

        {#if content.length===0}
          <div class="empty">
            Nenhum arquivo em <b>{contentKind}/</b> ainda.
            <br/>Clique em <b>Adicionar {contentKind}</b> para explorar o catálogo.
          </div>
        {:else if visibleContent.length===0}
          <div class="empty">Nenhum arquivo instalado corresponde a <b>{contentFilter}</b>.</div>
        {:else}
          <div class="installed-grid">
            {#each visibleContent as file}
              <div class="installed-card"
                   class:selected={selectedItems.has(file.filename)}
                   role="button" tabindex="0"
                   on:click={() => toggleSelection(file.filename)}
                   on:keydown={(event) => (event.key === 'Enter' || event.key === ' ') && toggleSelection(file.filename)}>
                <input type="checkbox" class="item-checkbox"
                       checked={selectedItems.has(file.filename)}
                       on:click|stopPropagation={() => toggleSelection(file.filename)} />
                <div class="catalog-icon" style="width:36px; height:36px; font-size:14px;">
                  {#if file.icon_url}
                    <img src={file.icon_url} alt=""/>
                  {:else}
                    <span>{contentKind==='mods'?'◆':contentKind==='plugins'?'⬡':'◇'}</span>
                  {/if}
                </div>
                <div class="installed-meta">
                  <b title={file.title || file.filename}>
                    {file.title || file.filename}
                    {#if file.source === 'curseforge'}<span class="source-badge cf">CurseForge</span>{/if}
                  </b>
                  <small>{#if file.installed_version}Versão: {file.installed_version} · {/if}{formatBytes(file.size)} · {file.filename}</small>
                </div>
              </div>
            {/each}
          </div>

          {#if selectedItems.size > 0}
            <div class="bulk-actions">
              <button class="danger" on:click={openContentDelete}>
                Remover {selectedItems.size} arquivo(s) selecionado(s)
              </button>
            </div>
          {/if}
        {/if}
      </section>

      {#if catalogOpen}
        <div class="modal-overlay" role="presentation" on:click|self={closeCatalog} on:keydown={(e)=>e.key==='Escape'&&closeCatalog()}>
          <div class="modal catalog-modal">
            <div class="modal-head">
              <div>
                <h3>Adicionar {contentKind}</h3>
                <p>Explore por nome, autor ou descrição. Filtros: {contentVersion || '—'} · {contentLoader}</p>
              </div>
              <button class="modal-close" on:click={closeCatalog} disabled={installingBatch}>✕</button>
            </div>

            <div class="catalog-search-container">
              <div class="source-switch compact">
                <button class:active={contentSource==='modrinth'} on:click={()=>setContentSource('modrinth')}>Modrinth</button>
                <button class:active={contentSource==='curseforge'} on:click={()=>setContentSource('curseforge')}>CurseForge</button>
                <span class="source-hint">{contentSource==='curseforge' ? (cfStatus?.message || 'Proxy público do CurseForge') : 'Catálogo oficial'}</span>
              </div>
              <div class="catalog-search">
                <input bind:value={catalogQuery}
                       placeholder={contentSource==='curseforge' ? 'Pesquisar no CurseForge (ex.: jei, create)...' : 'Pesquisar no Modrinth (ex.: sodium, worldedit)...'}
                       on:keydown={(e)=>e.key==='Enter'&&runCatalogSearch()}/>
                <button class="secondary" on:click={() => showCatalogFilters = !showCatalogFilters} title="Filtros Avançados">⚙ Filtros</button>
                <button class="primary" on:click={() => runCatalogSearch()} disabled={catalogLoading || !contentVersion}>
                  {catalogLoading?'Buscando...':'Buscar'}
                </button>
              </div>

              {#if showCatalogFilters}
                <div class="catalog-advanced-filters">
                  {#if contentSource === 'modrinth'}
                    <label>
                      Categoria
                      <select bind:value={catalogCategory} on:change={() => runCatalogSearch()}>
                        <option value="all">Todas as categorias</option>
                        <option value="adventure">Aventura</option>
                        <option value="exploration">Exploração</option>
                        <option value="worldgen">Geração de Mundo</option>
                        <option value="magic">Magia</option>
                        <option value="technology">Tecnologia</option>
                        <option value="decoration">Decoração</option>
                        <option value="equipment">Equipamentos</option>
                        <option value="optimization">Otimização</option>
                        <option value="utility">Utilidades</option>
                        <option value="library">Biblioteca (APIs)</option>
                      </select>
                    </label>
                  {:else}
                    <span class="source-hint">O CurseForge filtra automaticamente por versão e modloader.</span>
                  {/if}
                </div>
              {/if}
            </div>

            {#if catalogError}<div class="notice">{catalogError}</div>{/if}

            {#if catalogLoading}
              <div class="catalog-loading"><div class="spinner"></div> Consultando {contentSource === 'curseforge' ? 'CurseForge' : 'Modrinth'}…</div>
            {:else if results.length===0}
              <div class="empty">Nenhum resultado para <b>{contentVersion}</b> em <b>{contentLoader}</b> na fonte <b>{contentSource === 'curseforge' ? 'CurseForge' : 'Modrinth'}</b>.</div>
            {:else}
              <div class="catalog-grid" bind:this={catalogScroll}>
                {#each results as item}
                  <div class="catalog-card"
                       class:selected={catalogSelected.has(item.project_id)}
                       class:installed={isInstalled(item.project_id)}
                       role="button" tabindex="0"
                       aria-pressed={catalogSelected.has(item.project_id)}
                       on:click={() => toggleCatalogSelection(item)}
                       on:keydown={(e)=>(e.key==='Enter'||e.key===' ')&&toggleCatalogSelection(item)}>
                    {#if !isInstalled(item.project_id)}
                      <input type="checkbox" class="item-checkbox"
                             checked={catalogSelected.has(item.project_id)}
                             on:click|stopPropagation={() => toggleCatalogSelection(item)} />
                    {/if}
                    <div class="catalog-icon">
                      {#if item.icon_url}<img src={item.icon_url} alt="" loading="lazy"/>
                      {:else}<span>{item.title.slice(0,1).toUpperCase()}</span>{/if}
                    </div>
                    <div class="catalog-text">
                      <b>{item.title} <span class="source-badge" class:cf={item.source==='curseforge'}>{item.source === 'curseforge' ? 'CF' : 'MR'}</span></b>
                      <small>{item.description || `Projeto ${item.source === 'curseforge' ? 'CurseForge' : 'Modrinth'}`}</small>
                      <span class="catalog-downloads">⇩ {item.downloads.toLocaleString('pt-BR')}{#if item.author} · por {item.author}{/if}</span>
                      {#if !isInstalled(item.project_id)}
                        <button type="button" class="catalog-details" on:click|stopPropagation={() => openCatalogDetail(item)}>Detalhes e versões</button>
                      {/if}
                    </div>
                    {#if isInstalled(item.project_id)}
                      <span class="installed-badge">Já instalado</span>
                    {/if}
                  </div>
                {/each}
                {#if catalogHasMore}<div class="catalog-sentinel" use:observeCatalog>{catalogLoadingMore ? 'Carregando mais resultados…' : 'Role para carregar mais'}</div>{/if}
              </div>
            {/if}

            {#if catalogDetail}
              <div class="detail-sheet">
                <div class="detail-head">
                  <div class="catalog-icon big">
                    {#if catalogDetail.icon_url}<img src={catalogDetail.icon_url} alt=""/>
                    {:else}<span>{catalogDetail.title.slice(0,1).toUpperCase()}</span>{/if}
                  </div>
                  <div>
                    <h4>{catalogDetail.title} <span class="source-badge" class:cf={catalogDetail.source==='curseforge'}>{catalogDetail.source === 'curseforge' ? 'CF' : 'MR'}</span></h4>
                    {#if catalogDetail.version_number}<small class="version-tag">Versão: {catalogDetail.version_number}</small>{/if}
                    <small>{catalogDetail.downloads.toLocaleString('pt-BR')} downloads{#if catalogDetail.author} · por {catalogDetail.author}{/if}</small>
                  </div>
                  <button class="modal-close" on:click={closeCatalogDetail}>✕</button>
                </div>
                <p>{catalogDetail.description || 'Sem descrição fornecida.'}</p>

                {#if modVersions.length > 0}
                  <div class="version-picker">
                    <label for="content-version-select">Versão usada ao instalar</label>
                    <select id="content-version-select" bind:value={selectedModVersion} on:change={()=>catalogDetail && (selectedModVersions={...selectedModVersions,[catalogDetail.project_id]:selectedModVersion})}>
                      {#each modVersions as v}
                        <option value={v.id}>{v.version_number} ({v.game_versions.join(', ')})</option>
                      {/each}
                    </select>
                  </div>
                {/if}

                <p class="detail-hint">
                  {catalogSelected.has(catalogDetail.project_id)
                    ? 'Selecionado. Use Instalar Selecionados no rodapé.'
                    : 'Clique no cartão para selecionar. Depois use Instalar Selecionados.'}
                </p>
              </div>
            {/if}

            <div class="modal-footer-batch">
              <span>{catalogSelected.size} item(ns) selecionado(s)</span>
              <div class="batch-actions">
                <button class="secondary" on:click={closeCatalog} disabled={installingBatch}>Cancelar</button>
                <button class="primary" on:click={installBatch} disabled={catalogSelected.size === 0 || installingBatch}>
                  {installingBatch ? 'Instalando...' : 'Instalar Selecionados'}
                </button>
              </div>
            </div>
          </div>
        </div>
      {/if}
      {#if updateModalOpen}
        <div class="modal-overlay" role="presentation" on:click|self={()=>!updateInstallingContent&&(updateModalOpen=false)} on:keydown={(e)=>e.key==='Escape'&&!updateInstallingContent&&(updateModalOpen=false)}>
          <div class="modal update-modal">
            <div class="modal-head"><div><h3>Atualizações disponíveis</h3><p>Selecione os itens que deseja atualizar. Dependências podem ser desmarcadas individualmente.</p></div><button class="modal-close" on:click={()=>updateModalOpen=false} disabled={updateInstallingContent}>✕</button></div>
            {#if contentUpdates.length===0}<div class="empty">Tudo atualizado.</div>{:else}
              <div class="update-list">
                {#each contentUpdates as item}
                  <label class="update-row"><input type="checkbox" checked={selectedContentUpdates.has(item.key)} on:change={()=>toggleContentUpdate(item.key)}/><span><b>{item.title || item.filename}</b><small>{item.current_version} → <strong>{item.latest_version}</strong> · {item.source === 'curseforge' ? 'CurseForge' : 'Modrinth'}{#if item.dependency} · dependência{/if}</small></span></label>
                {/each}
              </div>
              <div class="modal-footer-batch"><span>{selectedContentUpdates.size} de {contentUpdates.length} selecionado(s)</span><div class="batch-actions"><button class="secondary" on:click={()=>selectedContentUpdates=new Set()} disabled={updateInstallingContent}>Desmarcar todos</button><button class="primary" on:click={installSelectedContentUpdates} disabled={!selectedContentUpdates.size||updateInstallingContent}>{updateInstallingContent?'Atualizando…':'Atualizar selecionados'}</button></div></div>
            {/if}
          </div>
        </div>
      {/if}

    {:else if activeTab==='worlds'}
      <section class="settings-card">
        <div class="card-head">
          <div><h3>Mundos do servidor</h3><p>Troque, crie e organize mundos com segurança. O servidor precisa estar desligado para alterar arquivos.</p></div>
          <div style="display:flex;gap:8px;flex-wrap:wrap;justify-content:flex-end;">
            {#if server.kind !== 'terraria'}
              <button class="secondary" on:click={cleanWorldTrash} disabled={worldBusy || server.status !== 'offline'}>ESVAZIAR LIXEIRA</button>
              <button class="secondary" on:click={()=>worldImportInput?.click()} disabled={worldBusy || worldImporting || server.status !== 'offline'}>{worldImporting ? 'IMPORTANDO…' : 'IMPORTAR ZIP'}</button>
              <input bind:this={worldImportInput} type="file" accept=".zip,application/zip" hidden on:change={importWorld}/>
            {/if}
            <button class="primary" on:click={()=>{worldAction='create';worldName='';}} disabled={worldBusy}>＋ Criar mundo</button>
          </div>
        </div>
        {#if worlds.some(world => world.universe_configured)}
          <div class="inline-warning">Universe detectado. Para trocar, renomear ou excluir mundos, confira antes os nomes configurados no plugin.</div>
        {/if}
        <div style="display:flex;gap:10px;margin:16px 0;align-items:center;flex-wrap:wrap;"><input bind:value={worldSearch} placeholder="Buscar mundo..." style="flex:1;min-width:220px"/><span class="field-hint">{worlds.filter(world => !worldSearch.trim() || world.name.toLowerCase().includes(worldSearch.trim().toLowerCase())).length} encontrado(s)</span></div>
        {#if worldAction}
          <div class="settings-card" style="margin:16px 0;padding:16px;">
            <div class="card-head"><div><h4>{worldAction==='create'?'Criar mundo':worldAction==='duplicate'?'Duplicar mundo':'Renomear mundo'}</h4><p>O servidor precisa estar desligado.</p></div></div>
            {#if worldAction==='duplicate' || worldAction==='rename'}
              <label>Mundo de origem<select bind:value={selectedWorld}>{#each worlds as world}<option value={world.name}>{world.name}</option>{/each}</select></label>
            {/if}
            <div class="form-grid">
              <label>{worldAction==='create'?'Nome do mundo':'Novo nome'}{#if worldAction==='create'}<input bind:value={worldName} placeholder="survival-2"/>{:else}<input bind:value={worldTarget} placeholder="survival-2"/>{/if}</label>
              {#if worldAction==='create'}
                <label>Seed<input bind:value={worldSeed} placeholder="vazio = aleatória"/></label>
                {#if server.kind === 'terraria'}
                  <label>Tamanho<select bind:value={terrariaWorldSize}><option value={1}>Pequeno</option><option value={2}>Médio</option><option value={3}>Grande</option></select></label>
                  <label>Dificuldade<select bind:value={terrariaWorldDifficulty}><option value={0}>Clássico</option><option value={1}>Expert</option><option value={2}>Master</option><option value={3}>Journey</option></select></label>
                  <small class="field-hint">Usa os parâmetros oficiais do Terraria. Mundos .wld existentes não serão sobrescritos.</small>
                {:else}
                  <label>Tipo<select bind:value={worldType}><option value="minecraft:normal">Normal</option><option value="minecraft:flat">Plano</option><option value="minecraft:amplified">Amplificado</option><option value="minecraft:large_biomes">Biomas grandes</option></select></label>
                {/if}
              {/if}
            </div>
            <div style="display:flex;gap:10px;margin-top:14px;"><button class="primary" on:click={submitWorldAction} disabled={worldBusy}>CONFIRMAR</button><button class="secondary" on:click={()=>worldAction=''}>CANCELAR</button></div>
          </div>
        {/if}
        {#if worldsLoading}
          <div class="empty">Carregando mundos...</div>
        {:else if worlds.length===0}
          <div class="empty">Nenhum mundo detectado. Crie um mundo ou inicie o servidor para o Minecraft gerar o mundo padrão.</div>
        {:else}
          <div class="installed-grid">
            {#each worlds.filter(world => !worldSearch.trim() || world.name.toLowerCase().includes(worldSearch.trim().toLowerCase())) as world}
              <div class="installed-card" class:selected={world.active}>
                <div class="catalog-icon world-icon" style="width:36px;height:36px;font-size:14px;" aria-hidden="true"></div>
                <div class="installed-meta"><b>{world.name}{#if world.active}<span class="source-badge">ATIVO</span>{/if}</b><small>{formatBytes(world.size_bytes)} · {world.has_level_dat ? 'level.dat encontrado' : 'pasta encontrada'} · Dimensões: {world.dimensions?.length ? world.dimensions.join(', ') : 'nenhuma detectada'}</small></div>
                <div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:10px;">
                  {#if !world.active}<button class="secondary" on:click={()=>activateWorld(world.name)} disabled={worldBusy}>ATIVAR</button>{/if}
                  {#if server.kind !== 'terraria'}
                    <button class="secondary" on:click={()=>{selectedWorld=world.name;worldTarget='';worldAction='duplicate';}} disabled={worldBusy}>DUPLICAR</button>
                    <button class="secondary" on:click={()=>{selectedWorld=world.name;worldTarget='';worldAction='rename';}} disabled={worldBusy}>RENOMEAR</button>
                    <button class="secondary" on:click={()=>backupWorld(world.name)} disabled={worldBusy}>BACKUP</button>
                  {/if}
                  <button class="secondary" on:click={()=>openWorldFolder(world.name)} disabled={worldBusy}>ABRIR PASTA</button>
                  {#if server.kind !== 'terraria' && !world.active}<button class="danger-outline" on:click={()=>deleteWorld(world.name)} disabled={worldBusy}>EXCLUIR</button>{/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>

    {:else if activeTab==='manage'}
      <section class="settings-card file-manager">
        <div class="card-head">
          <div><h3>Arquivos e configurações</h3><p>Navegue pela pasta do servidor e edite arquivos de texto, incluindo configurações de plugins.</p></div>
          <button class="secondary" on:click={()=>loadServerFiles(filePath)} disabled={fileLoading}>ATUALIZAR</button>
        </div>
        <div class="file-breadcrumb"><button class="secondary" on:click={()=>loadServerFiles('')}>Servidor</button>{#if filePath}<span>/</span><button class="secondary" on:click={()=>loadServerFiles(parentFilePath())}>{parentFilePath() || 'Servidor'}</button><span class="file-current">{filePath}</span>{/if}</div>
        <div class="file-manager-grid">
          <div class="file-list">
            {#if fileLoading}<div class="catalog-loading"><div class="spinner"></div> Lendo arquivos…</div>
            {:else if serverFiles.length === 0}<div class="empty">Nenhum arquivo nesta pasta.</div>
            {:else}{#each serverFiles as entry (entry.path)}
              <button class="file-entry" class:active={selectedFile===entry.path} on:click={()=>openServerFile(entry)}>
                <span class="file-entry-icon" class:folder={entry.directory} class:file={!entry.directory} aria-hidden="true"></span><span><b>{entry.name}</b><small>{entry.directory ? 'Pasta' : formatBytes(entry.size)}</small></span><span>›</span>
              </button>
            {/each}{/if}
          </div>
          <div class="file-editor">
            {#if selectedFile}
              <div class="file-editor-head"><b>{selectedFile}</b><button class="primary" on:click={saveServerFile} disabled={fileSaving || !fileDirty}>{fileSaving ? 'SALVANDO…' : 'SALVAR ARQUIVO'}</button></div>
              <div class="code-editor">
                <pre class="file-highlight" bind:this={fileHighlightEl} aria-hidden="true">{@html highlightCode(fileContent, selectedFile)}</pre>
                <textarea class="file-textarea" bind:this={fileEditorEl} bind:value={fileContent} on:input={()=>fileDirty=true} on:scroll={syncFileEditorScroll} spellcheck="false" aria-label="Editor de arquivo"></textarea>
              </div>
              {#if server.status !== 'offline'}<small class="field-hint">Pare o servidor para salvar alterações.</small>{/if}
            {:else}<div class="empty">Selecione um arquivo de texto para editar.<br/><small>Arquivos binários e links simbólicos ficam protegidos.</small></div>{/if}
          </div>
        </div>
      </section>
    {:else if activeTab==='config'}
      <div class="config-tabs" role="tablist" aria-label="Seções das configurações">
        <button class:active={configSection==='server'} on:click={()=>configSection='server'}>
          <b>Servidor</b><small>Memória, Java e pasta</small>
        </button>
        {#if server.kind !== 'terraria'}<button class:active={configSection==='properties'} on:click={()=>configSection='properties'}>
          <b>Mundo e rede</b><small>server.properties</small>
        </button>{/if}
        {#if server.kind === 'terraria'}<button class:active={configSection==='terraria'} on:click={()=>{configSection='terraria';loadTerrariaWorldConfig();loadTerrariaWorlds();}}>
          <b>Mundo Terraria</b><small>Configuração e arquivos .wld</small>
        </button>{/if}
        <button class:active={configSection==='e4all'} on:click={()=>configSection='e4all'}>
          <b>e4all</b><small>Link e compartilhamento</small>
        </button>
        <button class:active={configSection==='integrations'} on:click={()=>configSection='integrations'}>
           <b>Integrações</b><small>CurseForge e Shadow Tunnel</small>

        </button>
        <button class:active={configSection==='backups'} on:click={()=>configSection='backups'}>
          <b>Backups</b><small>Cópias do servidor</small>
        </button>
        <button class:active={configSection==='transfer'} on:click={()=>configSection='transfer'}>
          <b>Transferência</b><small>Exportar e importar ZIP</small>
        </button>
        <button class:active={configSection==='monitoring'} on:click={()=>configSection='monitoring'}>
          <b>Monitoramento</b><small>Histórico de CPU e jogadores</small>
        </button>
        <button class:active={configSection==='updates'} on:click={()=>configSection='updates'}>
          <b>Atualizações</b><small>Versão e rollback</small>
        </button>
      </div>

      {#if configSection==='server'}
      <section class="settings-card">
        <div class="card-head">
          <div>
            <h3>Servidor</h3>
            <p>Identidade, pasta, memória e executável do Java.</p>
          </div>
        </div>
        <div class="form-grid">
          <label>Nome do servidor<input bind:value={server.server_name}/></label>
          <label>Versão atual<input bind:value={server.version}/></label>
          <label>
            Tipo / modloader
            <select bind:value={server.loader} on:change={() => { if (server.loader === 'magma') server.base_loader = 'neoforge'; else if (['arclight','mohist'].includes(server.loader)) server.base_loader = 'forge'; }}>
              {#each serverTypes as type}<option value={type.id}>{type.name}</option>{/each}
            </select>
          </label>
          <label>Pasta do servidor<input bind:value={server.server_dir}/></label>
          <label>Memória (GB)<input type="number" min="1" max="64" bind:value={server.memory_limit_gb}/></label>
          {#if server.kind !== 'terraria'}<label>Executável do Java (avançado)<input bind:value={server.java_path} placeholder="java"/></label>{/if}
        </div>
        {#if server.kind !== 'terraria'}<div class="java-check">
          <span class:ok={server.java_detected}>●</span>
          <div>
            <b>{server.java_detected ? `Java ${server.java_major ?? '?'} detectado` : 'Java não detectado'}</b>
            <small>{server.java_managed ? 'Runtime gerenciado pelo ShadowPainel' : server.java_path} · necessário: Java {server.required_java_major}</small>
          </div>
          <button class="secondary" on:click={()=>ensureJava(server.version)} disabled={javaPreparing}>
            {javaPreparing ? 'PREPARANDO...' : 'PREPARAR JAVA AUTOMATICAMENTE'}
          </button>
        </div>
        <p class="field-hint">O painel baixa o Java correto do Adoptium quando necessário. Você não precisa instalar Java manualmente.</p>{/if}
        {#if server.kind === 'terraria'}<p class="field-hint">Terraria usa o launcher nativo e não exige Java, EULA, server.properties ou rede do Minecraft.</p>{/if}
        <div class="button-row">
          <button class="primary" on:click={saveConfig}>SALVAR CONFIGURAÇÃO <span>→</span></button>
          <button class="secondary" on:click={openServerFolder}>ABRIR PASTA DO SERVIDOR</button>
        </div>
      </section>
      {/if}

      {#if configSection==='terraria' && server.kind === 'terraria'}
      <section class="settings-card terraria-world-settings">
        <div class="card-head">
          <div><h3>Mundo Terraria</h3><p>Defina o mundo, as regras de entrada e a rede do servidor dedicado.</p></div>
          <button class="secondary" on:click={()=>{loadTerrariaWorldConfig(true);loadTerrariaWorlds();}} disabled={terrariaConfigLoading || terrariaWorldsLoading}>ATUALIZAR</button>
        </div>
        {#if terrariaConfigLoading}<div class="catalog-loading"><div class="spinner"></div> Carregando configuração…</div>{/if}
        <div class="props-grid">
          <div class="prop-group"><span class="prop-label">Nome do mundo</span><div class="prop-control"><input bind:value={terrariaWorldConfig.name} placeholder="Meu mundo Terraria" /></div></div>
          <div class="prop-group"><span class="prop-label">Tamanho</span><div class="prop-control"><select bind:value={terrariaWorldConfig.size}><option value="small">Pequeno</option><option value="medium">Médio</option><option value="large">Grande</option></select></div></div>
          <div class="prop-group"><span class="prop-label">Dificuldade</span><div class="prop-control"><select bind:value={terrariaWorldConfig.difficulty}><option value="classic">Classic</option><option value="expert">Expert</option><option value="master">Master</option><option value="journey">Journey</option></select></div></div>
          <div class="prop-group"><span class="prop-label">Seed</span><div class="prop-control"><input bind:value={terrariaWorldConfig.seed} placeholder="Deixe vazio para gerar" /></div></div>
          <div class="prop-group" style="grid-column:1 / -1"><span class="prop-label">Caminho do arquivo .wld</span><div class="prop-control"><input bind:value={terrariaWorldConfig.world_path} placeholder="Caminho opcional para o mundo .wld" /></div></div>
          <div class="prop-group"><span class="prop-label">Máximo de jogadores</span><div class="prop-control"><input type="number" min="1" max="255" bind:value={terrariaWorldConfig.max_players} /></div></div>
          <div class="prop-group"><span class="prop-label">Porta</span><div class="prop-control"><input type="number" min="1" max="65535" bind:value={terrariaWorldConfig.port} /></div></div>
          <div class="prop-group"><span class="prop-label">Senha</span><div class="prop-control"><input type="password" bind:value={terrariaWorldConfig.password} placeholder="Opcional" /></div></div>
          <div class="prop-group"><span class="prop-label">MOTD</span><div class="prop-control"><input bind:value={terrariaWorldConfig.motd} placeholder="Mensagem do servidor" /></div></div>
          <div class="prop-group"><span class="prop-label">UPnP</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={terrariaWorldConfig.upnp} on:click={()=>terrariaWorldConfig.upnp=!terrariaWorldConfig.upnp}>{terrariaWorldConfig.upnp ? '✓ Ativado' : '✕ Desativado'}</button></div></div>
          <div class="prop-group"><span class="prop-label">Secure</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={terrariaWorldConfig.secure} on:click={()=>terrariaWorldConfig.secure=!terrariaWorldConfig.secure}>{terrariaWorldConfig.secure ? '✓ Ativado' : '✕ Desativado'}</button></div></div>
        </div>
        <div class="button-row"><button class="primary" on:click={saveTerrariaWorldConfig} disabled={terrariaConfigSaving || terrariaConfigLoading}>{terrariaConfigSaving ? 'SALVANDO...' : 'SALVAR CONFIGURAÇÃO'}</button></div>
      </section>

      <section class="settings-card terraria-world-settings">
        <div class="card-head"><div><h3>Mundos disponíveis</h3><p>Arquivos .wld encontrados na pasta do servidor.</p></div><span class="mod-badge">{terrariaWorlds.length} ARQUIVO(S)</span></div>
        {#if terrariaWorldsLoading}<div class="catalog-loading"><div class="spinner"></div> Listando mundos…</div>
        {:else if terrariaWorlds.length === 0}<div class="empty">Nenhum arquivo .wld encontrado.</div>
        {:else}<div class="installed-grid">{#each terrariaWorlds as world (world.path || world.name)}<div class="installed-card" class:selected={world.active}><div class="catalog-icon world-icon" aria-hidden="true">◈</div><div class="installed-meta"><b>{world.filename || world.name}{#if world.active}<span class="source-badge">ATIVO</span>{/if}</b><small>{world.path || 'Caminho não informado'}{world.size_bytes ? ` · ${formatBytes(world.size_bytes)}` : ''}{world.status ? ` · ${world.status}` : ''}</small></div></div>{/each}</div>{/if}
      </section>
      {/if}

      {#if configSection==='monitoring'}
      <section class="settings-card">
        <div class="card-head"><div><h3>Monitoramento</h3><p>Histórico da sessão atual. A coleta funciona enquanto o painel está aberto.</p></div><button class="secondary" on:click={()=>metricHistory=[]}>LIMPAR HISTÓRICO</button></div>
        <div class="health-grid">
          <div class="health-item level-ok"><span class="health-dot level-ok"></span><div><b>CPU atual</b><small>{server.cpu_percent.toFixed(1)}%</small></div></div>
          <div class="health-item level-ok"><span class="health-dot level-ok"></span><div><b>RAM do servidor</b><small>{formatBytes(server.memory_mb*1024*1024)}</small></div></div>
          <div class="health-item level-ok"><span class="health-dot level-ok"></span><div><b>Jogadores</b><small>{server.players} online</small></div></div>
        </div>
        <div style="overflow:auto;margin-top:16px"><table class="data-table"><thead><tr><th>Hora</th><th>CPU</th><th>RAM</th><th>Jogadores</th></tr></thead><tbody>{#each [...metricHistory].reverse() as point}<tr><td>{point.time}</td><td>{point.cpu.toFixed(1)}%</td><td>{formatBytes(point.memory*1024*1024)}</td><td>{point.players}</td></tr>{:else}<tr><td colspan="4">Aguardando dados do servidor...</td></tr>{/each}</tbody></table></div>
      </section>
      {/if}

      {#if configSection==='integrations'}
      <section class="settings-card">
        <div class="card-head">
          <div><h3>CurseForge</h3><p>Use o proxy público ou informe uma chave oficial da API.</p></div>
          <span class="mod-badge">CURSEFORGE</span>
        </div>
        <div class="cf-status-line">
          <span class="status-dot" class:online={cfStatus?.ok}></span>
          <span>
            {#if cfChecking}
              Verificando conexão…
            {:else if cfStatus}
              {cfStatus.mode === 'official' ? 'API oficial' : 'Proxy público'} · {cfStatus.configured ? 'chave configurada' : 'sem chave'} · {cfStatus.ok ? 'disponível' : 'indisponível'}
            {:else}
              Status não verificado
            {/if}
          </span>
          <button class="secondary" on:click={checkCurseForge} disabled={cfChecking}>Verificar</button>
        </div>
        {#if cfStatus?.message}<div class="cf-status-message">{cfStatus.message}</div>{/if}
        <div class="cf-key-row">
          <input type="password" bind:value={cfKey}
                 placeholder={server.curseforge_configured ? 'Chave salva — informe outra para substituir' : 'Cole sua API key oficial (opcional)'}/>
          <button class="primary" on:click={()=>saveCurseForgeKey(false)} disabled={cfSaving || !cfKey.trim()}>
            {cfSaving ? 'VALIDANDO...' : 'VALIDAR E SALVAR'}
          </button>
          {#if server.curseforge_configured}
            <button class="secondary" on:click={()=>saveCurseForgeKey(true)} disabled={cfSaving}>REMOVER CHAVE</button>
          {/if}
        </div>
       <p class="field-hint">Sem chave, o painel usa api.curse.tools. A chave oficial evita limites do proxy e é armazenada apenas no config local.</p>
       </section>
       <section class="settings-card">
         <div class="card-head"><div><h3>PLAYIT.GG</h3><p>Use o agente oficial para publicar o servidor sem abrir portas no roteador.</p></div><span class="mod-badge">AGENTE LOCAL</span></div>
         <div class="cf-status-line">
           <span class="status-dot" class:online={playit.running}></span>
           <span>{playit.running ? 'Agente Playit em execução' : playit.installed ? 'Agente encontrado, mas parado' : 'Agente não encontrado'}</span>
           <button class="secondary" on:click={loadPlayit} disabled={playitLoading}>ATUALIZAR</button>
         </div>
         <div class="form-grid">
           <label>Executável (opcional)<input bind:value={playitExecutable} placeholder="playit ou caminho completo" /></label>
           <label>Status<input value={playit.message || 'não verificado'} readonly /></label>
         </div>
         <div class="setup-note">
           <b>Como usar</b>
           <span>O agente precisa rodar nesta mesma máquina do servidor. Instale-o, conclua a vinculação no navegador e crie um túnel TCP apontando para <code>127.0.0.1:{props.server_port || 25565}</code>. Não abra portas no roteador: o Playit faz o encaminhamento. Amigos entram pelo endereço público e não precisam instalar o agente.</span>
         </div>
         <div class="setup-note">
           <b>Jogar com amigos</b>
           <span>Veja o passo a passo visual para instalar e vincular o agente, criar túneis Java e Bedrock e testar o endereço público.</span>
           <a class="secondary link-button" href="https://notedarck.github.io/SiteShadowPainelPlayit/" target="_blank" rel="noopener noreferrer">ABRIR GUIA PLAYIT ↗</a>
         </div>
         {#if playitError}<div class="inline-warning">{playitError}</div>{/if}
         <div class="button-row">
           {#if !playit.running}<button class="primary" on:click={()=>playitAction('start')} disabled={playitLoading}>{playitLoading ? 'INICIANDO...' : 'INICIAR PLAYIT'}</button>{:else}<button class="secondary danger-outline" on:click={()=>playitAction('stop')} disabled={playitLoading}>PARAR PLAYIT</button>{/if}
           <a class="secondary" href={playit.docs_url} target="_blank" rel="noreferrer">BAIXAR AGENTE ↗</a>
         </div>
       </section>
       <section class="settings-card">
         <div class="card-head"><div><h3>SHADOW TUNNEL</h3><p>Configure e controle o túnel pelo Gateway API.</p></div><span class="mod-badge">GATEWAY</span></div>
         <div class="form-grid">
           <label>Nome do túnel<input bind:value={shadowTunnel.name} placeholder="meu-tunel" /></label>
           <label>Destino local<input bind:value={shadowTunnel.local_destination} placeholder="127.0.0.1:25565" /></label>
           <label>Tipo<select bind:value={shadowTunnel.local_type}><option value="tcp">TCP</option><option value="udp">UDP</option></select></label>
           <label>Status<input value={shadowTunnel.status || 'desconhecido'} readonly /></label>
           <label>Endereço público TCP<input value={shadowTunnel.public_tcp_address} readonly /></label>
           <label>Endereço público UDP<input value={shadowTunnel.public_udp_address} readonly /></label>
          </div>
          <div class="setup-note">
            <b>Configuração do plugin</b>
            <span>Instale o ShadowTunnel no servidor Paper e configure o Gateway API em <code>plugins/ShadowTunnel/config.yml</code>. O painel usa <code>SHADOW_TUNNEL_API_URL</code> (padrão <code>http://127.0.0.1:9100</code>) e, opcionalmente, <code>SHADOW_TUNNEL_API_TOKEN</code>. Reinicie o plugin após alterar a configuração.</span>
          </div>
          {#if shadowTunnelError}<div class="inline-warning">{shadowTunnelError}</div>{/if}
          <div class="button-row">
            <button class="primary" on:click={()=>shadowTunnelAction('create')} disabled={shadowTunnelLoading || !shadowTunnel.name.trim()}>CRIAR TÚNEL</button>
           <button class="secondary" on:click={()=>shadowTunnelAction('connect')} disabled={shadowTunnelLoading}>INICIAR CONEXÃO</button>
           <button class="secondary danger-outline" on:click={()=>shadowTunnelAction('disconnect')} disabled={shadowTunnelLoading}>DESCONECTAR</button>
           <button class="secondary" on:click={loadShadowTunnel} disabled={shadowTunnelLoading}>ATUALIZAR</button>
         </div>
       </section>
       {/if}


      {#if configSection==='backups'}
      <section class="settings-card">
        <div class="card-head">
          <div><h3>Backups</h3><p>Cópias ZIP da pasta do servidor, sem logs, bibliotecas e arquivos baixáveis.</p></div>
          <button class="secondary" on:click={()=>loadBackups(true)} disabled={backupsLoading}>
            {backupsLoading ? 'Carregando...' : 'Atualizar'}
          </button>
        </div>
        <div class="auto-backup-row">
          <div>
            <b>Backup automático antes de instalar</b>
            <small>Protege o mundo e as configurações antes de adicionar mods, plugins ou datapacks.</small>
          </div>
          <button class="toggle-btn" class:active={server.auto_backup} on:click={toggleAutoBackup} disabled={autoBackupSaving}>
            {server.auto_backup ? '✓' : '✕'}
          </button>
        </div>
        <div class="backup-create">
          <input bind:value={backupName} placeholder="Nome opcional (padrão: data e hora)"/>
          <button class="primary" on:click={createBackup}
                  disabled={backupCreating || server.installing || server.status !== 'offline'}>
            {backupCreating ? 'CRIANDO...' : 'CRIAR BACKUP'}
          </button>
        </div>
        {#if server.status !== 'offline' || server.installing}
          <div class="inline-warning">Pare o servidor e aguarde instalações terminarem para criar um backup consistente.</div>
        {/if}
        {#if backupsLoading}
          <div class="catalog-loading"><div class="spinner"></div> Lendo backups…</div>
        {:else if backups.length === 0}
          <div class="empty">Nenhum backup encontrado.</div>
        {:else}
          <div class="backup-list">
            {#each backups as backup (backup.name)}
              <div class="backup-row">
                <div>
                  <b>{backup.name}</b>
                  <small>{backup.created} · {formatBytes(backup.size)}</small>
                </div>
                <div class="backup-actions">
                  {#if backupPendingRestore === backup.name}
                    <button class="primary" on:click={()=>restoreBackup(backup.name)}>CONFIRMAR RESTAURAÇÃO</button>
                    <button class="secondary" on:click={()=>backupPendingRestore=''}>CANCELAR</button>
                  {:else if backupPendingDelete === backup.name}
                    <button class="danger" on:click={()=>confirmDeleteBackup(backup.name)}>CONFIRMAR</button>
                    <button class="secondary" on:click={()=>backupPendingDelete=''}>CANCELAR</button>
                  {:else}
                    <button class="secondary" on:click={()=>backupPendingRestore=backup.name}>RESTAURAR</button>
                    <button class="secondary" on:click={()=>downloadBackup(backup.name)}>BAIXAR</button>
                    <button class="secondary danger-outline" on:click={()=>backupPendingDelete=backup.name}>EXCLUIR</button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>
      {/if}

      {#if configSection==='transfer'}
      <section class="settings-card">
        <div class="card-head">
          <div>
            <h3>Exportar servidor</h3>
            <p>Compacta mundo, mods, plugins, configurações e o jar em um ZIP pronto para outro ShadowPainel.</p>
          </div>
          <button class="secondary" on:click={openExportFolder}>ABRIR DOWNLOADS</button>
        </div>
        <div class="transfer-row">
          <div>
            <b>{server.server_name}</b>
            <small>{server.version || 'sem versão'} · {server.loader} · {server.server_dir}</small>
          </div>
          <button class="primary" on:click={exportServerPackage}
                  disabled={exportBusy || !server.installed || server.installing || server.status !== 'offline'}>
            {exportBusy ? 'EXPORTANDO...' : 'EXPORTAR .ZIP'}
          </button>
        </div>
        {#if !server.installed}
          <div class="inline-warning">Instale o servidor antes de exportar.</div>
        {:else if server.status !== 'offline' || (server.installing && !server.transferring)}
          <div class="inline-warning">Pare o servidor e aguarde instalações para gerar um ZIP consistente.</div>
        {:else if server.transferring && !exportBusy}
          <div class="inline-warning">Aguarde a transferência atual terminar.</div>
        {/if}
        {#if exportPath}
          <div class="transfer-result">
            <span>ÚLTIMO ZIP EXPORTADO</span>
            <b>{exportPath}</b>
            <small>Copie o arquivo para o outro computador e importe-o abaixo.</small>
          </div>
        {/if}
        <p class="field-hint">O ZIP é salvo em Downloads. Pastas de backups, logs, cache e arquivos temporários ficam de fora.</p>
      </section>

      <section class="settings-card">
        <div class="card-head">
          <div>
            <h3>Importar servidor</h3>
            <p>Selecione um ZIP exportado por outro ShadowPainel. A pasta de destino precisa estar vazia.</p>
          </div>
          <span class="mod-badge">ZIP</span>
        </div>
        <div class="transfer-import">
          <label>Pasta de destino<input bind:value={transferDir} placeholder="~/Minecraft/ServidorImportado"/></label>
          <button class="primary" on:click={chooseServerExportFile}
                  disabled={transferImporting || server.installing || server.status !== 'offline'}>
            {transferImporting ? 'IMPORTANDO...' : 'ESCOLHER ZIP E IMPORTAR'}
          </button>
          <input bind:this={transferInput} type="file" accept=".zip,application/zip" hidden on:change={importServerPackage} />
        </div>
        {#if transferImporting}
          <div class="catalog-loading"><div class="spinner"></div> Enviando e extraindo o servidor…</div>
        {/if}
        {#if server.status !== 'offline' || (server.installing && !server.transferring)}
          <div class="inline-warning">Pare o servidor e aguarde instalações antes de importar.</div>
        {:else if server.transferring && !transferImporting}
          <div class="inline-warning">Aguarde a transferência atual terminar.</div>
        {/if}
        <p class="field-hint">O servidor importado vira o servidor ativo. O servidor atual continua salvo na lista e pode ser reaberto depois.</p>
      </section>
      {/if}

      {#if configSection==='updates'}
      <section class="settings-card">
        <div class="card-head">
          <div><h3>Atualizações</h3><p>Baixe e abra o instalador oficial. Feche o ShadowPainel para concluir.</p></div>
          <button class="secondary" on:click={checkUpdates} disabled={updateChecking}>
            {updateChecking ? 'VERIFICANDO...' : 'VERIFICAR AGORA'}
          </button>
        </div>
        {#if updateError}<div class="inline-warning">{updateError}</div>{/if}
        {#if updateInfo}
          <div class="update-grid">
            <div><span>VERSÃO ATUAL</span><b>{updateInfo.current_version}</b></div>
            <div><span>ÚLTIMA VERSÃO</span><b>{updateInfo.latest_version}</b></div>
            <div><span>INSTALADOR</span><b>{updateInfo.asset_name || 'indisponível'}</b><small>{updateInfo.asset_size ? formatBytes(updateInfo.asset_size) : ''}</small></div>
          </div>
          {#if updateInfo.available}
            <div class="update-available">
              <div><b>Atualização disponível</b><small>O download é verificado por SHA-256 antes de abrir. Seu mundo e configurações são preservados; um backup do config é salvo antes.</small></div>
              <button class="primary" on:click={installUpdate} disabled={updateApplying || !updateInfo.asset_name}>
                {updateApplying ? 'PREPARANDO...' : 'BAIXAR E ABRIR INSTALADOR'}
              </button>
            </div>
          {:else}
            <div class="empty">Você já está na versão mais recente.</div>
          {/if}
          {#if updateInfo.notes}
            <details class="release-notes">
              <summary>Novidades desta versão</summary>
              <pre>{updateInfo.notes}</pre>
            </details>
          {/if}
          <div class="button-row">
            <a class="secondary link-button" href={updateInfo.release_url} target="_blank" rel="noreferrer">ABRIR NO GITHUB</a>
            {#if updateInfo.can_rollback}
              <button class="secondary" on:click={rollbackUpdate} disabled={updateApplying}>VOLTAR À VERSÃO ANTERIOR</button>
            {/if}
          </div>
        {:else if !updateChecking}
          <div class="empty">Não foi possível carregar as atualizações.</div>
        {/if}
        <p class="field-hint">O botão “Voltar” baixa o instalador da versão anterior registrada e abre para você. Não substitui arquivos silenciosamente.</p>
      </section>
      {/if}

      {#if configSection==='properties' && server.kind !== 'terraria'}
      <section class="settings-card">
        <div class="card-head" style="padding-bottom: 16px;">
          <div><h3 style="display:flex; align-items:center; gap:8px;"><span style="font-size:20px; color:var(--accent);">📄</span> server.properties</h3></div>
          <div style="display:flex; gap:10px; align-items:center;">
            {#if savedProps}<span style="color:var(--green); font-size:12px; font-family:'DM Mono';">✓ Salvo</span>{/if}
            <button class="secondary" on:click={saveServerProperties} disabled={loadingProps}>
              {loadingProps ? 'Salvando...' : 'Salvar Alterações'}
            </button>
          </div>
        </div>

        <div class="props-grid">
          <div class="prop-group" style="grid-column: 1 / 2;">
            <span class="prop-label">MOTD (Mensagem do dia)</span>
            <div class="prop-control"><input bind:value={props.motd} placeholder="Servidor ShadowPainel" /></div>
            <small>motd=Servidor ShadowPainel</small>
          </div>
          <div class="prop-group" style="grid-column: 2 / 3;">
            <span class="prop-label">Vagas</span>
            <div class="prop-control"><input type="number" bind:value={props.max_players} min="1" max="1000" /></div>
            <small>max-players=20</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Modo de jogo</span>
            <div class="prop-control">
              <select bind:value={props.gamemode}>
                <option value="survival">Sobrevivência</option>
                <option value="creative">Criativo</option>
                <option value="adventure">Aventura</option>
                <option value="spectator">Espectador</option>
              </select>
            </div>
            <small>gamemode=survival</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Dificuldade</span>
            <div class="prop-control">
              <select bind:value={props.difficulty}>
                <option value="peaceful">Pacífico</option>
                <option value="easy">Fácil</option>
                <option value="normal">Normal</option>
                <option value="hard">Difícil</option>
              </select>
            </div>
            <small>difficulty=easy</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Whitelist</span>
            <div class="prop-control toggle-control">
              <button class="toggle-btn" class:active={props.white_list} on:click={() => props.white_list = !props.white_list}>
                {#if props.white_list}✓{:else}✕{/if}
              </button>
            </div>
            <small>white-list=false</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Pirata (Offline Mode)</span>
            <div class="prop-control toggle-control">
              <button class="toggle-btn" class:active={!props.online_mode} on:click={() => props.online_mode = !props.online_mode}>
                {#if !props.online_mode}✓{:else}✕{/if}
              </button>
            </div>
            <small>online-mode=true</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Voar</span>
            <div class="prop-control toggle-control">
              <button class="toggle-btn" class:active={props.allow_flight} on:click={() => props.allow_flight = !props.allow_flight}>
                {#if props.allow_flight}✓{:else}✕{/if}
              </button>
            </div>
            <small>allow-flight=true</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Forçar o Gamemode</span>
            <div class="prop-control toggle-control">
              <button class="toggle-btn" class:active={props.force_gamemode} on:click={() => props.force_gamemode = !props.force_gamemode}>
                {#if props.force_gamemode}✓{:else}✕{/if}
              </button>
            </div>
            <small>force-gamemode=false</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">Proteção no Spawn</span>
            <div class="prop-control">
              <div class="number-input">
                <span>🛡️</span>
                <input type="number" bind:value={props.spawn_protection} min="0" max="1000" style="text-align:center; border:none; background:transparent;" />
                <div class="num-buttons">
                  <button on:click={() => props.spawn_protection++}>+</button>
                  <button on:click={() => props.spawn_protection = Math.max(0, props.spawn_protection - 1)}>-</button>
                </div>
              </div>
            </div>
            <small>spawn-protection=0</small>
          </div>
          <div class="prop-group">
            <span class="prop-label">É necessário um pacote de recursos</span>
            <div class="prop-control toggle-control">
              <button class="toggle-btn" class:active={props.require_resource_pack} on:click={() => props.require_resource_pack = !props.require_resource_pack}>
                {#if props.require_resource_pack}✓{:else}✕{/if}
              </button>
            </div>
            <small>require-resource-pack=false</small>
          </div>
          <div class="prop-group" style="grid-column: 1 / -1;">
            <span class="prop-label">Pacote de recursos</span>
            <div class="prop-control"><input bind:value={props.resource_pack} placeholder="https://exemplo.com/pacote.zip" /></div>
            <small>resource-pack=</small>
          </div>
          <div class="prop-group" style="grid-column: 1 / -1;">
            <span class="prop-label">Solicitação do pacote de recursos</span>
            <div class="prop-control"><input bind:value={props.resource_pack_prompt} placeholder="Você precisa baixar o pacote para jogar!" /></div>
            <small>resource-pack-prompt=</small>
          </div>
        </div>

        <div class="settings-subhead"><h4>Mundo, desempenho e rede</h4><p>Essas opções são gravadas no server.properties e normalmente exigem reiniciar o servidor.</p></div>
        <div class="props-grid">
          <div class="prop-group"><span class="prop-label">Nome do mundo</span><div class="prop-control"><input bind:value={props.level_name} /></div><small>level-name</small></div>
          <div class="prop-group"><span class="prop-label">Seed</span><div class="prop-control"><input bind:value={props.level_seed} placeholder="vazio = aleatória" /></div><small>level-seed</small></div>
          <div class="prop-group"><span class="prop-label">Tipo de mundo</span><div class="prop-control"><select bind:value={props.level_type}><option value="minecraft:normal">Normal</option><option value="minecraft:flat">Plano</option><option value="minecraft:amplified">Amplificado</option><option value="minecraft:large_biomes">Biomas grandes</option></select></div><small>level-type</small></div>
          <div class="prop-group"><span class="prop-label">Porta do servidor</span><div class="prop-control"><input type="number" min="1" max="65535" bind:value={props.server_port} /></div><small>server-port</small></div>
          <div class="prop-group"><span class="prop-label">Distância de visão</span><div class="prop-control"><input type="number" min="3" max="32" bind:value={props.view_distance} /></div><small>view-distance</small></div>
          <div class="prop-group"><span class="prop-label">Distância de simulação</span><div class="prop-control"><input type="number" min="3" max="32" bind:value={props.simulation_distance} /></div><small>simulation-distance</small></div>
          <div class="prop-group"><span class="prop-label">PvP</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.pvp} on:click={() => props.pvp = !props.pvp}>{#if props.pvp}✓{:else}✕{/if}</button></div><small>pvp</small></div>
          <div class="prop-group"><span class="prop-label">Comandos de bloco</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.enable_command_block} on:click={() => props.enable_command_block = !props.enable_command_block}>{#if props.enable_command_block}✓{:else}✕{/if}</button></div><small>enable-command-block</small></div>
          <div class="prop-group"><span class="prop-label">Monstros</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.spawn_monsters} on:click={() => props.spawn_monsters = !props.spawn_monsters}>{#if props.spawn_monsters}✓{:else}✕{/if}</button></div><small>spawn-monsters</small></div>
          <div class="prop-group"><span class="prop-label">Animais</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.spawn_animals} on:click={() => props.spawn_animals = !props.spawn_animals}>{#if props.spawn_animals}✓{:else}✕{/if}</button></div><small>spawn-animals</small></div>
          <div class="prop-group"><span class="prop-label">Estruturas</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.generate_structures} on:click={() => props.generate_structures = !props.generate_structures}>{#if props.generate_structures}✓{:else}✕{/if}</button></div><small>generate-structures</small></div>
          <div class="prop-group"><span class="prop-label">Nether</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.allow_nether} on:click={() => props.allow_nether = !props.allow_nether}>{#if props.allow_nether}✓{:else}✕{/if}</button></div><small>allow-nether</small></div>
          <div class="prop-group"><span class="prop-label">Hardcore</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={props.hardcore} on:click={() => props.hardcore = !props.hardcore}>{#if props.hardcore}✓{:else}✕{/if}</button></div><small>hardcore</small></div>
        </div>
        <div class="settings-subhead"><h4>Ícone do servidor</h4><p>PNG estático de 64×64 pixels salvo como server-icon.png na pasta do servidor.</p></div>
        <div class="icon-upload-row">
          <span class:ok={props.icon_exists} class="icon-status">{props.icon_exists ? '✓ Ícone instalado' : '○ Nenhum ícone instalado'}</span>
          <input bind:this={iconInput} type="file" accept="image/png" on:change={uploadServerIcon} />
        </div>
        <div style="display:grid; grid-template-columns: 1fr 1fr; gap:20px; margin-top:24px; padding-top:20px; border-top:1px dashed var(--border);">
          <div class="prop-group">
            <span class="prop-label">Fuso horário</span>
            <div class="prop-control">
              <select bind:value={props.timezone}>
                <option value="America/Sao_Paulo">America/Sao_Paulo</option>
                <option value="America/New_York">America/New_York</option>
                <option value="Europe/London">Europe/London</option>
                <option value="UTC">UTC</option>
              </select>
            </div>
          </div>
          <div class="prop-group">
            <span class="prop-label">Ambiente</span>
            <div class="prop-control">
              <select bind:value={props.java_version}>
                <option value="Java 17">Java 17</option>
                <option value="Java 21">Java 21</option>
                <option value="Java 25">Java 25</option>
              </select>
            </div>
          </div>
        </div>

        <div class="settings-subhead"><h4>Meus amigos conseguem entrar?</h4><p>Teste local da porta, firewall, internet e roteador. Nenhum teste consegue garantir acesso externo sozinho.</p></div>
        <div class="network-actions">
          <button class="primary" on:click={checkNetwork} disabled={networkChecking}>
            {networkChecking ? 'TESTANDO...' : 'TESTAR CONEXÃO'}
          </button>
          <button class="secondary" on:click={useNextPort}>USAR PRÓXIMA PORTA LIVRE</button>
          <button class="secondary" on:click={openServerFolder}>ABRIR PASTA</button>
           {#if server.e4all.use_e4all}
             <button class="secondary" on:click={()=>{configSection='e4all';}}>VER LINK E4ALL</button>
           {/if}
        </div>
        {#if networkResult}
          <div class="network-summary">
            <b>{networkResult.summary}</b>
            <small>Porta {networkResult.port}{#if networkResult.local_ip} · IP local {networkResult.local_ip}{/if}{#if networkResult.public_ip} · IP público {networkResult.public_ip}{/if}</small>
          </div>
          <div class="network-checks">
            {#each networkResult.checks as check (check.id)}
              <div class="network-check level-{check.level}">
                <span class="health-dot level-{check.level}"></span>
                <div><b>{check.label}</b><small>{check.detail}</small></div>
              </div>
            {/each}
          </div>
          <div class="network-tip">{networkResult.recommendation}</div>
        {/if}

        <div class="settings-subhead"><h4>Convites e whitelist</h4><p>Só quem estiver na lista entra quando a whitelist está ativa. Use o nome exato do jogador.</p></div>
        <div class="whitelist-head">
          <div>
            <b>{whitelist.enabled ? 'Whitelist ativa' : 'Whitelist desativada'}</b>
            <small>{whitelist.online_mode ? 'Contas originais: o UUID é consultado na Mojang.' : 'Contas offline: o UUID é calculado pelo nome.'}</small>
          </div>
          <button class:active={whitelist.enabled} class="toggle-btn" on:click={toggleWhitelist}>{whitelist.enabled ? '✓' : '✕'}</button>
        </div>
        <div class="whitelist-add">
          <input bind:value={whitelistName} placeholder="Nome do jogador" on:keydown={(e)=>e.key==='Enter'&&addWhitelist()}/>
          <button class="primary" on:click={()=>addWhitelist()} disabled={whitelistSaving || !whitelistName.trim()}>
            {whitelistSaving ? 'CONVIDANDO...' : 'CONVIDAR'}
          </button>
        </div>
        {#if whitelistLoading}
          <div class="catalog-loading"><div class="spinner"></div> Lendo whitelist…</div>
        {:else if whitelist.entries.length === 0}
          <div class="empty">Nenhum jogador convidado ainda.</div>
        {:else}
          <div class="whitelist-list">
            {#each whitelist.entries as entry (entry.uuid)}
              <div class="whitelist-row">
                <div><b>{entry.name}</b><small class="mono">{entry.uuid}</small></div>
                <button class="secondary danger-outline" on:click={()=>removeWhitelist(entry.name)}>REMOVER</button>
              </div>
            {/each}
          </div>
        {/if}
      </section>
      {/if}

      {#if configSection==='e4all' && server.e4all.use_e4all}
      <section class="settings-card">
        <div class="card-head">
          <div><h3>e4all</h3><p>Configuração do mod para abrir um mundo LAN pela internet.</p></div>
          <span class="mod-badge">MODRINTH · e4all</span>
        </div>

        <div class="e4all-link-box">
          <div>
            <span>LINK PÚBLICO ATUAL <em class:active={e4allActive}>{e4allStatusLabel}</em></span>
            {#if resolvedE4allLink}
              <b class="mono">{resolvedE4allLink}</b>
              <small>Fonte: {resolvedE4allSource || 'e4all'}{#if e4allCheckedAt} · verificado {new Date(e4allCheckedAt).toLocaleTimeString('pt-BR')}{/if}. Compartilhe este endereço com os jogadores.</small>
            {:else}
              <b class="mono muted">Aguardando o e4all gerar o domínio…</b>
              <small>Abra o mundo no Minecraft com o e4all e use “Abrir para LAN”. O link aparecerá aqui automaticamente.</small>
            {/if}
          </div>
          <div class="e4all-link-actions">
            {#if resolvedE4allLink}
              <button class="primary" on:click={copyE4allLink}>COPIAR LINK</button>
              <button class="secondary" on:click={shareWhatsApp}>WHATSAPP</button>
              <button class="secondary" on:click={shareDiscord}>DISCORD</button>
              <button class="secondary" on:click={shareE4all}>COMPARTILHAR</button>
            {/if}
            <button class="secondary" on:click={loadE4allLink} disabled={e4allLinkLoading}>
              {e4allLinkLoading ? 'PROCURANDO...' : 'ATUALIZAR LINK'}
            </button>
          </div>
        </div>
        {#if resolvedE4allLink && e4allQrSvg}
          <div class="qr-share">
            <div class="qr-box">{@html e4allQrSvg}</div>
            <div><b>QR Code do convite</b><small>Aponte a câmera do celular para entrar. O domínio pode expirar quando o mundo for fechado.</small></div>
          </div>
        {/if}

        <div class="e4-folder" style="display:grid;grid-template-columns:1fr auto auto;gap:10px;margin-bottom:16px;">
          <label style="display:flex;flex-direction:column;gap:8px;color:var(--muted);font:500 10px 'DM Mono';letter-spacing:.7px;">
            Pasta do Minecraft
            <input bind:value={server.e4all.minecraft_dir} placeholder="~/.minecraft"
                   style="background:var(--bg);border:1px solid var(--border);border-radius:6px;padding:11px;color:var(--text);font:12px 'DM Mono';outline:none"/>
          </label>
          <button class="secondary" on:click={checkE4all} disabled={checkingE4}>
            {checkingE4 ? 'Verificando...' : 'Verificar'}
          </button>
          <button class="secondary" on:click={loadE4allFromFile}>Ler do arquivo</button>
        </div>

        <div style="display:flex;gap:10px;margin-bottom:14px;flex-wrap:wrap; margin-top: 16px;">
          <button class="secondary" on:click={scanLaunchers} disabled={scanningLaunchers}>
            {scanningLaunchers ? 'Procurando...' : '🔍 Procurar e4all.toml'}
          </button>
        </div>

        {#if launcherCandidates.length > 0}
          <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(280px,1fr));gap:10px;margin-bottom:20px;">
            {#each launcherCandidates as c}
              <button
                style="text-align:left;background:var(--panel-2);border:1px solid var(--border);border-radius:8px;padding:12px;cursor:pointer;color:var(--text);transition:0.2s;"
                on:mouseenter={(e) => (e.currentTarget as HTMLButtonElement).style.borderColor = 'var(--accent)'}
                on:mouseleave={(e) => (e.currentTarget as HTMLButtonElement).style.borderColor = 'var(--border)'}
                on:click={() => pickLauncherPath(c.path)}>
                <b style="display:block;font-size:12px;color:#fff;">{c.label}</b>
                <small style="display:block;color:var(--muted);font-size:10px;margin-top:4px;word-break:break-all;">{c.path}</small>
                <small style="display:block;margin-top:8px;font-family:'DM Mono';font-size:10px;">
                  <span class:yes={c.config_exists}>✓ e4all.toml encontrado</span>
                </small>
              </button>
            {/each}
          </div>
        {/if}

        {#if e4status}
          {#if e4status.dir_exists}
            <div class="e4-rows" style="display:grid;grid-template-columns:1fr;gap:12px;margin-bottom:16px;">
              <div class="e4-row" style="background:var(--panel-2);border-radius:7px;padding:12px 14px;">
                <span style="display:block;color:var(--faint);font:500 9px 'DM Mono';">ARQUIVO e4all.toml</span>
                <b class:yes={e4status.config_exists} class:maybe={!e4status.config_exists} style="display:block;margin-top:6px;font-size:13px;">{e4status.config_exists ? 'Encontrado' : 'Não encontrado'}</b>
                <small style="display:block;color:var(--faint);font-size:9px;margin-top:4px;word-break:break-all;">{e4status.config_path}</small>
              </div>
            </div>
          {/if}
          <div class="notice" style="margin:0 0 16px;">{e4status.message}</div>
        {/if}

        <div class="settings-subhead"><h4>Geral</h4><p>Controla se as funcionalidades de e4all (link, configuração, hospedagem) estão ativas.</p></div>
        <div class="e4all-options">
          <div class="prop-group" title="Ativa ou desativa as funcionalidades de e4all (link, configuração, hospedagem)."><span class="prop-label">Ativar e4all</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.use_e4all} on:click={() => server.e4all.use_e4all = !server.e4all.use_e4all}>{#if server.e4all.use_e4all}✓{:else}✕{/if}</button></div><small>useE4all</small></div>
          <div class="prop-group" title="Liga o compartilhamento LAN do e4all para amigos entrarem pelo domínio."><span class="prop-label">Compartilhar mundos LAN</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.host_enabled} on:click={() => server.e4all.host_enabled = !server.e4all.host_enabled}>{#if server.e4all.host_enabled}✓{:else}✕{/if}</button></div><small>hostEnabled</small></div>
          <div class="prop-group" title="Mantém o mundo rodando mesmo quando você abre o menu do jogo."><span class="prop-label">Não pausar enquanto hospeda</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.prevent_pause_while_hosting} on:click={() => server.e4all.prevent_pause_while_hosting = !server.e4all.prevent_pause_while_hosting}>{#if server.e4all.prevent_pause_while_hosting}✓{:else}✕{/if}</button></div><small>preventPauseWhileHosting</small></div>
          <div class="prop-group" title="Não mostra o endereço público no chat do Minecraft."><span class="prop-label">Esconder domínio no chat</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.hide_domain_in_chat} on:click={() => server.e4all.hide_domain_in_chat = !server.e4all.hide_domain_in_chat}>{#if server.e4all.hide_domain_in_chat}✓{:else}✕{/if}</button></div><small>hideDomainInChat</small></div>
        </div>

        <div class="settings-subhead"><h4>Hospedagem</h4><p>Controla como o mod compartilha o mundo com os amigos.</p></div>
        <div class="settings-subhead"><h4>Acesso</h4><p>Define quem pode entrar e como as contas são reconhecidas.</p></div>
        <div class="e4all-options">
          <div class="prop-group" title="Permite entrar sem conta original. Combine com a whitelist para controlar quem entra."><span class="prop-label">Contas offline</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.offline_mode} on:click={() => server.e4all.offline_mode = !server.e4all.offline_mode}>{#if server.e4all.offline_mode}✓{:else}✕{/if}</button></div><small>offlineMode</small></div>
          <div class="prop-group" title="Só permite jogadores aprovados na lista de convidados do e4all."><span class="prop-label">Usar whitelist</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.use_whitelist} on:click={() => server.e4all.use_whitelist = !server.e4all.use_whitelist}>{#if server.e4all.use_whitelist}✓{:else}✕{/if}</button></div><small>useWhiteList</small></div>
          <div class="prop-group" title="Restaura os comandos de servidor dedicado no mundo LAN."><span class="prop-label">Comandos de servidor dedicado</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.restore_dedicated_commands} on:click={() => server.e4all.restore_dedicated_commands = !server.e4all.restore_dedicated_commands}>{#if server.e4all.restore_dedicated_commands}✓{:else}✕{/if}</button></div><small>restoreDedicatedCommands</small></div>
        </div>

        <div class="settings-subhead"><h4>Voz e P2P</h4><p>Melhora a voz e tenta conexões diretas quando possível.</p></div>
        <div class="e4all-options">
          <div class="prop-group" title="Tenta conectar a voz do Simple Voice Chat direto entre os jogadores."><span class="prop-label">Simple Voice Chat P2P</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.voice_p2p_enabled} on:click={() => server.e4all.voice_p2p_enabled = !server.e4all.voice_p2p_enabled}>{#if server.e4all.voice_p2p_enabled}✓{:else}✕{/if}</button></div><small>voiceP2PEnabled</small></div>
          <div class="prop-group" title="Permite hospedar voz P2P quando você abre o mundo."><span class="prop-label">P2P como host</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.dialtone_host_enabled} on:click={() => server.e4all.dialtone_host_enabled = !server.e4all.dialtone_host_enabled}>{#if server.e4all.dialtone_host_enabled}✓{:else}✕{/if}</button></div><small>dialtoneHostEnabled</small></div>
          <div class="prop-group" title="Permite usar voz P2P quando você entra em outro mundo."><span class="prop-label">P2P como jogador</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.dialtone_player_enabled} on:click={() => server.e4all.dialtone_player_enabled = !server.e4all.dialtone_player_enabled}>{#if server.e4all.dialtone_player_enabled}✓{:else}✕{/if}</button></div><small>dialtonePlayerEnabled</small></div>
          <div class="prop-group" title="Remove o IP direto do relay das informações de conexão."><span class="prop-label">Ocultar IP direto do relay</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.dialtone_sanitize_ticket} on:click={() => server.e4all.dialtone_sanitize_ticket = !server.e4all.dialtone_sanitize_ticket}>{#if server.e4all.dialtone_sanitize_ticket}✓{:else}✕{/if}</button></div><small>dialtoneSanitizeTicket</small></div>
        </div>

        <div class="settings-subhead"><h4>Relay</h4><p>O relay é a ponte que permite entrar sem abrir portas.</p></div>
        <div class="e4all-options">
          <div class="prop-group" title="Escolhe automaticamente o relay com melhor conexão."><span class="prop-label">Escolher melhor relay</span><div class="prop-control toggle-control"><button class="toggle-btn" class:active={server.e4all.use_broker} on:click={() => server.e4all.use_broker = !server.e4all.use_broker}>{#if server.e4all.use_broker}✓{:else}✕{/if}</button></div><small>useBroker</small></div>
        </div>
        <div class="form-grid">
          <label>URL do broker<input bind:value={server.e4all.broker_url}></label>
          <label>URL do mapa de relays (P2P)<input bind:value={server.e4all.dialtone_relay_map}></label>
          <label>Relay fixo (host)<input bind:value={server.e4all.relay_host}></label>
          <label>Relay fixo (porta)<input type="number" min="1" max="65535" bind:value={server.e4all.relay_port}></label>
        </div>

        <div class="settings-subhead"><h4>Avançado · reconexão e tempos</h4></div>
        <div class="form-grid">
          <label>Tentativas de reconexão<input type="number" min="0" max="100" bind:value={server.e4all.reconnect_max_attempts}></label>
          <label>Atraso inicial (s)<input type="number" min="1" max="3600" bind:value={server.e4all.reconnect_base_delay_seconds}></label>
          <label>Keepalive (s)<input type="number" min="1" max="3600" bind:value={server.e4all.keepalive_interval_seconds}></label>
          <label>Espera do login (ms)<input type="number" min="0" max="600000" bind:value={server.e4all.login_ready_timeout_ms}></label>
          <label>Tempo de conexão ao relay (ms)<input type="number" min="100" max="600000" bind:value={server.e4all.relay_connect_timeout_ms}></label>
        </div>

        <div class="e4all-note" style="margin-top:16px;">
          <b>Como aplicar</b>
          <p>O e4all é um mod do cliente: só quem hospeda instala. O domínio é gerado pelo mod ao abrir o mundo em "Abrir para LAN". Salve com o Minecraft fechado e reabra o mundo LAN depois. No Android, use o JAR com sufixo <b>-android</b>; o P2P de voz pode não funcionar em redes com NAT restritivo.</p>
        </div>

        <div style="display:flex;gap:10px;margin-top:16px;">
          <button class="primary" on:click={saveE4all}>SALVAR NO e4all.toml <span>→</span></button>
          <button class="secondary" on:click={resetE4allDefaults}>Restaurar padrões</button>
        </div>
      </section>
      {/if}

    {:else if activeTab==='setup'}
      <section class="settings-card setup-card">
        <div class="card-head">
          <div>
            <h3>Instalação inicial do servidor</h3>
            <p>Instale manualmente ou aplique um modpack completo do Modrinth ou do CurseForge.</p>
          </div>
          <span class="mod-badge">ASSISTENTE</span>
        </div>

        <div class="setup-platforms" style="display:flex;gap:10px;margin:18px 0;">
          <button class:active={setup.kind !== 'terraria'} class="secondary" on:click={() => selectSetupPlatform('minecraft')}>
            ◇ Minecraft
            <small>Java, mods, plugins e modpacks</small>
          </button>
          <button class:active={setup.kind === 'terraria'} class="secondary" on:click={() => selectSetupPlatform('terraria')}>
            ◈ Terraria
            <small>Servidor oficial ou com tModLoader</small>
          </button>
        </div>

        <div class="setup-modes">
          <button class:active={setupMode==='manual'} on:click={()=>setSetupMode('manual')}>
            <b>Instalação manual</b>
            <small>Escolha versão, loader e pasta</small>
          </button>
          {#if setup.kind !== 'terraria'}
          <button class:active={setupMode==='modpack'} on:click={()=>setSetupMode('modpack')}>
            <b>Modpack</b>
            <small>Mods, configurações e loader de uma vez</small>
          </button>
          {/if}
        </div>

        <div class="setup-steps">
          <span class="current">1. Identidade e pasta</span>
          <span>2. {setupMode==='manual' ? 'Versão e loader' : 'Escolha do modpack'}</span>
          <span>3. Instalação automática</span>
        </div>

        <div class="form-grid">
          <label>
            Nome do servidor
            <input bind:value={setup.server_name} placeholder="Sobrevivência principal" on:input={()=>setupError=''}/>
            <small style="color: var(--faint); font-size: 11px; margin-top: 4px;">Este nome aparece no painel. Pode ser alterado depois.</small>
          </label>
          <label>
            Pasta do servidor
            <input bind:value={setup.server_dir} on:input={()=>setupError=''}/>
            <small style="color: var(--faint); font-size: 11px; margin-top: 4px;">Onde os arquivos do mundo serão salvos. Use o caminho completo.</small>
          </label>
          <label>Memória inicial (GB)
            <input type="number" min="1" max="64" bind:value={setup.memory_limit_gb}/>
          </label>
        </div>
        {#if setupPathConflict}
          <div class="inline-warning setup-path-warning">
            Esta pasta já pertence ao servidor ativo. Escolha outra pasta para criar uma nova instalação sem sobrescrever a atual.
          </div>
        {/if}

        {#if setup.kind !== 'terraria'}
        <div class="setup-java-note">
          <div>
            <b>Java {setupJavaMajor} será preparado automaticamente</b>
            <small>Você não precisa instalar Java. O painel baixa o runtime correto do Adoptium antes de iniciar.</small>
          </div>
          <button class="secondary" on:click={()=>ensureJava(setupVersion)} disabled={javaPreparing}>
            {javaPreparing ? 'PREPARANDO...' : 'PREPARAR AGORA'}
          </button>
        </div>
        {:else}
          <div class="setup-note terraria-note">
            <b>Arquivos oficiais e execução nativa</b>
            <span>O painel baixa o servidor diretamente da Terraria.org. Para mods, baixa o release oficial do tModLoader no GitHub. Terraria não precisa de Java nem de EULA do Minecraft.</span>
          </div>
        {/if}

        {#if setupMode === 'manual'}
          {#if setup.kind === 'terraria'}
            <div class="form-grid">
              <label>Versão do servidor Terraria
                <select bind:value={setupVersion}>
                  {#each terrariaVersions as version}<option value={version.id}>{version.id}</option>{/each}
                </select>
                <small>{terrariaSteamLoading ? 'Procurando a instalação da Steam…' : terrariaSteam?.terraria_installed ? `Steam encontrada: ${terrariaSteam.terraria_version || 'build local'}. Os arquivos da Steam podem estar mais atualizados que o ZIP da wiki.` : 'Selecione uma versão suportada pelo instalador oficial da Terraria.org. Instale Terraria pela Steam para detectar a build local.'}</small>
              </label>
              <label>Tipo de servidor
                <select bind:value={setup.loader}>
                  <option value="terraria-vanilla">Terraria vanilla (sem mods)</option>
                  <option value="terraria-tmodloader">tModLoader (com mods)</option>
                </select>
              </label>
              <label>Executável Terraria (opcional)
                <input bind:value={terrariaExecutable} placeholder="Detectado automaticamente; informe o caminho se necessário" />
                <small>O painel procura Steam no Windows, Linux e macOS e copia o executável selecionado para a pasta do servidor.</small>
                <button class="secondary" type="button" on:click={scanTerrariaLaunchers} disabled={scanningLaunchers}>{scanningLaunchers ? 'PROCURANDO…' : 'PROCURAR NA STEAM'}</button>
                {#if launcherCandidates.length}<select bind:value={terrariaExecutable}><option value="">Usar download oficial</option>{#each launcherCandidates as candidate}<option value={candidate.path}>{candidate.label} — {candidate.path}</option>{/each}</select>{/if}
              </label>
            </div>
            {#if terrariaSteam?.tmodloader_installed}
              <div class="inline-warning">tModLoader encontrado na Steam: {terrariaSteam.tmodloader_version || 'build local'}. A loja de mods será a Steam Workshop quando o modo tModLoader estiver selecionado.</div>
            {/if}
            {#if terrariaSteam?.terraria_installed}
              <label class="steam-source-toggle"><input type="checkbox" bind:checked={useSteamTerraria} /> Usar os arquivos atuais da Steam em vez do ZIP da Terraria.org</label>
            {/if}
          {:else}
            <div class="form-grid">
              <label>
                Versão do Minecraft
                <select bind:value={setupVersion}>
                  {#each versions as version}
                    <option value={version.id}>{version.id}</option>
                  {/each}
                </select>
              </label>
              <label>
                Tipo / modloader
                <select bind:value={setup.loader} on:change={() => { if (setup.loader === 'magma') setup.base_loader = 'neoforge'; else if (['arclight','mohist'].includes(setup.loader)) setup.base_loader = 'forge'; }}>
                  {#each serverTypes as type}
                    <option value={type.id}>{type.name} — {type.description}</option>
                  {/each}
                </select>
              </label>
            </div>
          {/if}

          <div class="setup-note">
            <b>{setup.kind === 'terraria' ? 'Depois da instalação' : 'Depois da instalação'}</b>
          <span>{setup.kind === 'terraria' ? 'O ShadowPainel controla o Terraria pelo console integrado, capturando saída, erros e comandos. O BAT continua disponível na pasta do servidor para diagnóstico/manual. No modo tModLoader, coloque os arquivos .tmod na pasta Mods do servidor.' : (setup.loader === 'forge' ? 'Para o Forge, o painel escolhe automaticamente a versão recomendada para o Minecraft selecionado. ' : '') + 'Você poderá administrar mods, plugins e datapacks na área de conteúdo, escolhendo entre Modrinth e CurseForge.'}</span>
          </div>

          <div class="setup-import">
            <div>
              <b>Já tem um server.jar?</b>
              <small>Use o arquivo que você baixou. Ele será salvo como <code>server.jar</code> na pasta acima; ela precisa estar vazia.</small>
            </div>
            <button class="secondary" type="button" on:click={()=>jarInput?.click()} disabled={jarImporting || server.installing || setupPathConflict}>
              {jarImporting ? 'ENVIANDO...' : 'USAR MEU SERVER.JAR'}
            </button>
            <input bind:this={jarInput} type="file" accept=".jar,application/java-archive" hidden on:change={importServerJar} />
          </div>

          <button class="primary" on:click={createServer} disabled={loading || !setupVersion || server.installing || setupPathConflict}>
            {#if loading}
              <span class="spinner" style="width: 14px; height: 14px; border-width: 2px; margin-right: 8px;"></span>
              BAIXANDO ARQUIVOS...
            {:else}
              INSTALAR E ABRIR PAINEL <span>→</span>
            {/if}
          </button>
        {:else}
          <div class="settings-subhead"><h4>Buscar modpack</h4><p>O instalador baixa o pacote, aplica overrides, instala o loader e prepara o EULA.</p></div>

          <div class="source-switch">
            <button class:active={modpackSource==='modrinth'} on:click={()=>setModpackSource('modrinth')}>Modrinth</button>
            <button class:active={modpackSource==='curseforge'} on:click={()=>setModpackSource('curseforge')}>CurseForge</button>
            <span class="source-hint">{modpackSource === 'curseforge' ? 'Proxy público ou chave oficial' : 'Catálogo oficial do Modrinth'}</span>
          </div>

          <div class="modpack-filters">
            <input bind:value={modpackQuery} placeholder="Buscar modpack (ex.: RLCraft, Fabulously Optimized)"
                   on:keydown={(e)=>e.key==='Enter'&&searchModpacks()}/>
            <select bind:value={modpackVersionFilter}>
              <option value="">Todas as versões</option>
              {#each versions as version}<option value={version.id}>{version.id}</option>{/each}
            </select>
            <select bind:value={modpackLoaderFilter}>
              <option value="">Todos os loaders</option>
              <option value="fabric">Fabric</option>
              <option value="forge">Forge</option>
              <option value="neoforge">NeoForge</option>
              <option value="quilt">Quilt</option>
            </select>
            <button class="primary" on:click={searchModpacks} disabled={modpackLoading || server.installing}>
              {modpackLoading ? 'BUSCANDO...' : 'BUSCAR'}
            </button>
          </div>

          {#if modpackError}<div class="inline-warning">{modpackError}</div>{/if}

          {#if modpackLoading}
            <div class="catalog-loading"><div class="spinner"></div> Consultando {modpackSource === 'curseforge' ? 'CurseForge' : 'Modrinth'}…</div>
          {:else if modpackResults.length === 0}
            <div class="empty">Nenhum modpack encontrado. Faça uma busca ou ajuste os filtros.</div>
          {:else}
            <div class="modpack-list">
              {#each modpackResults as item (item.project_id)}
                <button class="modpack-card" class:selected={modpackSelected?.project_id === item.project_id}
                        on:click={()=>openModpack(item)} disabled={modpackInstalling || server.installing}>
                  <div class="catalog-icon">
                    {#if item.icon_url}<img src={item.icon_url} alt="" loading="lazy"/>
                    {:else}<span>{item.title.slice(0,1).toUpperCase()}</span>{/if}
                  </div>
                  <div>
                    <b>{item.title} <span class="source-badge" class:cf={item.source==='curseforge'}>{item.source === 'curseforge' ? 'CF' : 'MR'}</span></b>
                    <small>{item.description || 'Modpack'}</small>
                    <span class="catalog-downloads">⇩ {(item.downloads || 0).toLocaleString('pt-BR')}{#if item.author} · por {item.author}{/if}</span>
                  </div>
                </button>
              {/each}
            </div>
          {/if}

          {#if modpackSelected}
            <div class="modpack-detail">
              <div class="modpack-detail-head">
                <div>
                  <b>{modpackSelected.title}</b>
                  <small>{modpackSelected.description || 'Modpack selecionado'}</small>
                </div>
                <span class="source-badge" class:cf={modpackSelected.source==='curseforge'}>{modpackSelected.source === 'curseforge' ? 'CURSEFORGE' : 'MODRINTH'}</span>
              </div>

              {#if modpackVersionsLoading}
                <div class="catalog-loading"><div class="spinner"></div> Carregando versões…</div>
              {:else if modpackVersions.length > 0}
                <label class="modpack-version">
                  Versão do modpack
                  <select bind:value={modpackVersion}>
                    {#each modpackVersions as v}
                      <option value={v.id}>{v.version_number}{#if v.game_versions?.length} · {v.game_versions.join(', ')}{/if}{#if v.loaders?.length} · {v.loaders.join(', ')}{/if}</option>
                    {/each}
                  </select>
                </label>
              {:else}
                <div class="inline-warning">Nenhuma versão compatível com os filtros. A instalação usará a versão mais recente disponível.</div>
              {/if}

              <label class="check-label modpack-eula">
                <span><input type="checkbox" bind:checked={modpackAcceptEula}/>Aceitar o EULA do Minecraft durante a instalação.</span>
                <small>Se não marcar, aceite depois na tela inicial antes de iniciar o servidor.</small>
              </label>

              <button class="primary" on:click={installModpack}
                      disabled={modpackInstalling || server.installing || modpackVersionsLoading || !setup.server_name.trim() || !setup.server_dir.trim() || setupPathConflict}>
                {#if modpackInstalling || server.installing}
                  <span class="spinner" style="width: 14px; height: 14px; border-width: 2px; margin-right: 8px;"></span>
                  INSTALANDO MODPACK...
                {:else}
                  INSTALAR MODPACK <span>→</span>
                {/if}
              </button>
            </div>
          {/if}

          <div class="setup-note">
            <b>Como funciona</b>
            <span>O servidor é criado na pasta informada. Se o modpack tiver server pack, ele é usado; caso contrário, os mods do manifesto são baixados no servidor. O EULA só é gravado se você marcar a opção acima.</span>
          </div>
        {/if}

        {#if setupError}
          <div class="inline-error setup-error" role="alert">
            <span>{setupError}</span>
            <div class="error-actions">
              <button class="secondary" on:click={setupMode==='manual'?createServer:installModpack}>TENTAR NOVAMENTE</button>
              <button class="secondary" on:click={()=>ensureJava(setupVersion)} disabled={javaPreparing}>BAIXAR JAVA</button>
              <button class="secondary" on:click={openServerFolder}>ABRIR PASTA</button>
              <button class="secondary" on:click={useNextPort}>USAR OUTRA PORTA</button>
            </div>
          </div>
        {/if}
      </section>
    {/if}

    {#if contentDeleteOpen}
      <div class="modal-overlay" role="presentation" on:click|self={()=>!deletingContent&&(contentDeleteOpen=false)} on:keydown={(e)=>e.key==='Escape'&&!deletingContent&&(contentDeleteOpen=false)}>
        <div class="modal danger-modal">
          <div class="modal-head">
            <div>
              <h3>Remover conteúdo</h3>
              <p>Os arquivos selecionados serão movidos de <b>{contentKind}/</b> para a lixeira.</p>
            </div>
            <button class="modal-close" on:click={()=>contentDeleteOpen=false} disabled={deletingContent}>✕</button>
          </div>
          <div class="danger-summary">
            <div><span>Arquivos</span><b>{selectedItems.size}</b></div>
            <div><span>Tipo</span><b>{contentKind}</b></div>
          </div>
          <p class="danger-warning">Os arquivos vão para a lixeira. Você poderá desfazer logo depois.</p>
          <div class="modal-actions">
            <button class="secondary" on:click={()=>contentDeleteOpen=false} disabled={deletingContent}>Cancelar</button>
            <button class="danger" on:click={deleteSelectedContent} disabled={deletingContent}>
              {deletingContent ? 'REMOVENDO...' : 'MOVER PARA A LIXEIRA'}
            </button>
          </div>
        </div>
      </div>
    {/if}

    {#if helpOpen}
      <div class="modal-overlay" role="presentation" on:click|self={()=>helpOpen=false} on:keydown={(e)=>e.key==='Escape'&&(helpOpen=false)}>
        <div class="modal help-modal">
          <div class="modal-head">
            <div>
              <h3>Como usar o ShadowPainel</h3>
              <p>Guia rápido das áreas principais.</p>
            </div>
            <button class="modal-close" on:click={()=>helpOpen=false}>✕</button>
          </div>
          <div class="help-grid">
            <div><b>Visão geral</b><p>Inicie, pare e acompanhe o console do servidor ativo. O EULA precisa ser aceito antes do primeiro início.</p></div>
            <div><b>Conteúdo</b><p>Instale mods, plugins e datapacks pelo Modrinth ou CurseForge. A versão e o loader vêm do servidor ativo.</p></div>
            <div><b>Configurações</b><p>Ajuste memória, Java, server.properties, CurseForge, e4all e backups. Backups exigem o servidor parado.</p></div>
            <div><b>Criar servidor</b><p>Use a instalação manual ou escolha um modpack. O painel baixa arquivos, aplica overrides e configura o loader.</p></div>
            <div><b>CurseForge</b><p>Sem chave, o painel usa o proxy api.curse.tools. Uma chave oficial pode ser validada e salva nas configurações.</p></div>
            <div><b>Segurança</b><p>Exclusões de servidor, conteúdo e backups pedem confirmação. O fechamento do app solicita o desligamento do servidor.</p></div>
            <div><b>Java automático</b><p>Se o Java estiver ausente ou na versão errada, use “Preparar Java”. O painel baixa o runtime correto do Adoptium.</p></div>
            <div><b>Rede e amigos</b><p>“Meus amigos conseguem entrar?” testa porta, firewall, internet e UPnP. Para evitar abrir portas, use o link e4all e compartilhe o QR Code.</p></div>
            <div><b>Whitelist</b><p>Convide pelo nome do jogador. Em servidor original, o UUID vem da Mojang; em conta offline, é calculado pelo painel.</p></div>
            <div><b>Atualizações</b><p>O painel verifica sozinho a cada 6 horas, baixa o instalador oficial, confere SHA-256 e abre. A versão anterior pode ser baixada de novo pelo botão de rollback.</p></div>
            <div><b>Desfazer</b><p>Conteúdo e backups removidos vão para uma lixeira temporária. Use “Desfazer” logo após a ação.</p></div>
          </div>
          <div class="modal-actions">
            <button class="primary" on:click={()=>helpOpen=false}>ENTENDI</button>
          </div>
        </div>
      </div>
    {/if}

    {#if deleteOpen}
      <div class="modal-overlay" role="presentation" on:click|self={closeDelete} on:keydown={(e)=>e.key==='Escape'&&closeDelete()}>
        <div class="modal danger-modal">
          <div class="modal-head">
            <div>
              <h3>Excluir servidor</h3>
              <p>Esta ação é permanente e apaga <b>todos</b> os arquivos da pasta do servidor.</p>
            </div>
            <button class="modal-close" on:click={closeDelete}>✕</button>
          </div>

          {#if deleteStep === 1}
            <div class="danger-summary">
              <div><span>Servidor</span><b>{server.server_name}</b></div>
              <div><span>Versão</span><b>{server.version || '—'}</b></div>
              <div><span>Pasta</span><b class="mono">{server.server_dir}</b></div>
            </div>
            <label class="check-label">
              <span><input type="checkbox" bind:checked={deleteAck}/>Entendo que os arquivos serão apagados permanentemente.</span>
              <small>Não é possível desfazer.</small>
            </label>
            <div class="modal-actions">
              <button class="secondary" on:click={closeDelete}>Cancelar</button>
              <button class="danger" disabled={!deleteAck} on:click={()=>deleteStep=2}>Continuar</button>
            </div>
          {:else}
            <p class="danger-warning">
              Para confirmar, digite exatamente o nome do servidor:
              <br/><b class="mono">{server.server_name}</b>
            </p>
            <input class="danger-input" bind:value={deleteName}
                   placeholder={server.server_name} autocomplete="off"/>
            <div class="modal-actions">
              <button class="secondary" on:click={()=>deleteStep=1} disabled={deleting}>Voltar</button>
              <button class="danger"
                disabled={deleting || deleteName.trim() !== server.server_name.trim()}
                on:click={confirmDelete}>
                {deleting ? 'EXCLUINDO...' : 'EXCLUIR DEFINITIVAMENTE'}
              </button>
            </div>
          {/if}
        </div>
      </div>
    {/if}

    <footer>
      <span>SHADOWPAINEL <b>v{APP_VERSION}</b></span>
      <span>RUST CORE · MULTIPLATAFORMA <i>●</i></span>
    </footer>
  </main>
</div>
