// Pylaios UI Design Review — Dual Theme (Swiss White & Liquid Glass) + Full Settings

const APP_ICONS = {
  vscode: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 3 4 2v14l-4 2-9.5-7.5L4 16l-1.5-1.2L6.2 12 2.5 9.2 4 8l3.5 2.5Z"/><path d="M17 3v18"/></svg>',
  typora: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 6h14"/><path d="M12 6v13"/><path d="M9 19h6"/><path d="M5 6v2"/><path d="M19 6v2"/></svg>',
  nvim: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 19V5l12 14V5"/><path d="m6 5 3-2"/><path d="m18 19-3 2"/></svg>',
  notepadpp: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z"/><path d="M14 3v5h5"/><path d="M9 13h6"/><path d="M12 10v6"/></svg>',
  obsidian: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 19 8 16 21 7 19 5 9 12 2"/><path d="m12 2 1 11 3 8"/><path d="m13 13 6-5"/></svg>',
  zed: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5h14L5 19h14"/></svg>',
  notepad: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="4" width="14" height="17" rx="2"/><path d="M9 2v4"/><path d="M15 2v4"/><path d="M9 11h6"/><path d="M9 15h4"/></svg>',
  klogg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12h4l2.5-6 4 12 2.5-6H21"/></svg>',
  diff: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="8" height="16" rx="1.5"/><rect x="13" y="4" width="8" height="16" rx="1.5"/><path d="M6 10h2"/><path d="M16 10h2"/><path d="M17 9v2"/></svg>',
  winmerge: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="12" cy="18" r="2.5"/><path d="M6 8.5V11a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3V8.5"/><path d="M12 14v1.5"/></svg>',
  mpv: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polygon points="10 8.5 16.5 12 10 15.5 10 8.5" fill="currentColor" stroke="none"/></svg>',
  edge: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3.6 9h16.8"/><path d="M3.6 15h16.8"/><path d="M12 3a13 13 0 0 1 0 18"/></svg>',
};

const APPS = [
  {
    id: 'profile:vscode_reuse',
    name: 'VS Code',
    preset: '复用窗口',
    altPreset: '独立新窗口 (-n)',
    altCmdTemplate: 'Code.exe -n "{path}"',
    pinyin: 'vscode bianjiqi bjq daima',
    aliases: 'code, vsc, 编辑器',
    source: '系统安装',
    path: 'C:\\Users\\Admin\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe',
    cwd: '{git_root}',
    cmdTemplate: 'Code.exe -r "{path}"',
    icon: 'vscode',
    bg: '#eff6ff',
    fg: '#1d4ed8',
    profiles: 3,
    visible: true,
  },
  {
    id: 'app:typora',
    name: 'Typora',
    preset: '阅读排版',
    altPreset: '源码模式打开',
    altCmdTemplate: 'Typora.exe --source-mode "{path}"',
    pinyin: 'typora markdown md yuedu yd',
    aliases: 'ty, md',
    source: '系统安装',
    path: 'C:\\Program Files\\Typora\\Typora.exe',
    cwd: '{dir}',
    cmdTemplate: 'Typora.exe "{path}"',
    icon: 'typora',
    bg: '#f4f4f5',
    fg: '#18181b',
    profiles: 1,
    visible: true,
  },
  {
    id: 'profile:wsl_nvim',
    name: 'WSL Neovim',
    preset: '终端编辑',
    altPreset: '以 root 权限编辑',
    altCmdTemplate: 'wt.exe wsl.exe sudo nvim "{wsl_path}"',
    pinyin: 'wsl neovim nvim vim zhongduan zd',
    aliases: 'nvim, vim, wsl',
    source: '系统安装',
    path: 'wt.exe wsl.exe nvim {wsl_path}',
    cwd: '{git_root}',
    cmdTemplate: 'wt.exe wsl.exe nvim "{wsl_path}"',
    icon: 'nvim',
    bg: '#ecfdf5',
    fg: '#047857',
    profiles: 2,
    visible: true,
  },
  {
    id: 'app:notepadpp',
    name: 'Notepad++',
    preset: '极速纯文本',
    altPreset: '只读模式 (-ro)',
    altCmdTemplate: 'notepad++.exe -ro "{path}"',
    pinyin: 'notepad++ jishiben jsb bianjiqi bjq',
    aliases: 'npp, bjq',
    source: 'Scoop',
    path: 'D:\\Scoop\\apps\\notepadplusplus\\current\\notepad++.exe',
    cwd: '{dir}',
    cmdTemplate: 'notepad++.exe "{path}"',
    icon: 'notepadpp',
    bg: '#f0fdf4',
    fg: '#15803d',
    profiles: 1,
    visible: true,
  },
  {
    id: 'app:obsidian',
    name: 'Obsidian',
    preset: '知识库',
    altPreset: '新标签页打开',
    altCmdTemplate: 'Obsidian.exe "{path}"',
    pinyin: 'obsidian biji bj zhishiku',
    aliases: 'ob, 笔记',
    source: '系统安装',
    path: 'C:\\Users\\Admin\\AppData\\Local\\Obsidian\\Obsidian.exe',
    cwd: '{dir}',
    cmdTemplate: 'Obsidian.exe "{path}"',
    icon: 'obsidian',
    bg: '#f5f3ff',
    fg: '#5b21b6',
    profiles: 1,
    visible: true,
  },
  {
    id: 'app:zed',
    name: 'Zed',
    preset: 'Rust 编辑器',
    altPreset: '新建工作区',
    altCmdTemplate: 'zed.exe -n "{path}"',
    pinyin: 'zed bianjiqi bjq',
    aliases: 'zed, bjq',
    source: '绿色目录',
    path: 'D:\\Tools\\Zed\\zed.exe',
    cwd: '{git_root}',
    cmdTemplate: 'zed.exe "{path}"',
    icon: 'zed',
    bg: '#eef2ff',
    fg: '#3730a3',
    profiles: 1,
    visible: true,
  },
  {
    id: 'app:notepad',
    name: '记事本',
    preset: '系统内置',
    altPreset: '新窗口打开',
    altCmdTemplate: 'ActivateAUMID(Microsoft.WindowsNotepad) "{path}"',
    pinyin: 'jishiben jsb notepad wenben',
    aliases: 'jsb, txt',
    source: 'MSIX / UWP',
    path: 'Microsoft.WindowsNotepad_8wekyb3d8bbwe!App',
    cwd: '{dir}',
    cmdTemplate: 'ActivateAUMID(Microsoft.WindowsNotepad) "{path}"',
    icon: 'notepad',
    bg: '#f8fafc',
    fg: '#334155',
    profiles: 1,
    visible: true,
  },
  {
    id: 'app:klogg',
    name: 'Klogg',
    preset: '大文件日志',
    altPreset: '多实例打开',
    altCmdTemplate: 'klogg.exe -m "{path}"',
    pinyin: 'klogg rizhi rz log dawenjian',
    aliases: 'log, 日志',
    source: '绿色目录',
    path: 'D:\\Portable\\klogg\\klogg.exe',
    cwd: '{dir}',
    cmdTemplate: 'klogg.exe "{path}"',
    icon: 'klogg',
    bg: '#fff7ed',
    fg: '#c2410c',
    profiles: 1,
    visible: true,
  },
  {
    id: 'profile:vscode_diff',
    name: 'VS Code Diff',
    preset: '双文件对比',
    altPreset: '独立窗口对比',
    altCmdTemplate: 'Code.exe -n --diff "{path[0]}" "{path[1]}"',
    pinyin: 'vscode diff duibi db',
    aliases: 'diff, 对比',
    source: '系统安装',
    path: 'Code.exe --diff {path[0]} {path[1]}',
    cwd: '{git_root}',
    cmdTemplate: 'Code.exe --diff "{path[0]}" "{path[1]}"',
    icon: 'diff',
    bg: '#eff6ff',
    fg: '#1d4ed8',
    profiles: 1,
    visible: true,
  },
  {
    id: 'app:winmerge',
    name: 'WinMerge',
    preset: '可视化合并',
    altPreset: '只读左侧对比',
    altCmdTemplate: 'WinMergeU.exe /wl /u "{path[0]}" "{path[1]}"',
    pinyin: 'winmerge diff duibi hebing hb',
    aliases: 'wm, merge',
    source: 'Scoop',
    path: 'D:\\Scoop\\apps\\winmerge\\current\\WinMergeU.exe',
    cwd: '{dir}',
    cmdTemplate: 'WinMergeU.exe /u "{path[0]}" "{path[1]}"',
    icon: 'winmerge',
    bg: '#fef3c7',
    fg: '#b45309',
    profiles: 1,
    visible: true,
  },
  {
    id: 'profile:mpv_stream',
    name: 'mpv 串流',
    preset: '无广告直播',
    altPreset: '画中画置顶',
    altCmdTemplate: 'mpv.exe --ontop --autofit=40% "{clean_url}"',
    pinyin: 'mpv shipin sp bofangqi bfq',
    aliases: 'mpv, 视频',
    source: 'Scoop',
    path: 'D:\\Scoop\\apps\\mpv\\current\\mpv.exe',
    cwd: '{dir}',
    cmdTemplate: 'mpv.exe --ytdl-format=best "{clean_url}"',
    icon: 'mpv',
    bg: '#faf5ff',
    fg: '#6b21a8',
    profiles: 2,
    visible: true,
  },
  {
    id: 'profile:browser_personal',
    name: 'Edge 个人配置',
    preset: '清洗后打开',
    altPreset: 'InPrivate 无痕打开',
    altCmdTemplate: 'msedge.exe --inprivate "{clean_url}"',
    pinyin: 'edge liulanqi llq browser',
    aliases: 'edge, 浏览器',
    source: '系统安装',
    path: 'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    cwd: '{dir}',
    cmdTemplate: 'msedge.exe --profile-directory="Profile 1" "{clean_url}"',
    icon: 'edge',
    bg: '#ecfeff',
    fg: '#0e7490',
    profiles: 2,
    visible: true,
  },
];

const SCENARIOS = {
  'repo-md': {
    name: 'DESIGN.md',
    path: 'D:\\Project\\Pylaios\\DESIGN.md',
    wslPath: '/mnt/d/Project/Pylaios/DESIGN.md',
    glyphType: 'default',
    glyphSvg: '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="16" y1="13" x2="8" y2="13"/><line x1="16" y1="17" x2="8" y2="17"/></svg>',
    badges: [
      { text: '14.2 KB', cls: '' },
      { text: '.git 仓库', cls: 'tag-brand' },
      { text: 'Code.exe 运行中', cls: 'tag-success' },
    ],
    alert: false,
    recommendedIds: ['profile:vscode_reuse', 'app:typora', 'profile:wsl_nvim', 'app:obsidian'],
    otherIds: ['app:notepadpp', 'app:zed', 'app:notepad', 'app:klogg'],
    previewTag: 'UTF-8 · 184 行',
    previewHtml: `
      <div class="preview-kv">
        <span class="preview-k">类型</span><span class="preview-v">Markdown 文档</span>
        <span class="preview-k">项目根</span><span class="preview-v mono">D:\\Project\\Pylaios</span>
        <span class="preview-k">规则命中</span><span class="preview-v">repo-markdown-smart</span>
      </div>
      <pre class="preview-code"># Pylaios 架构与功能设计文档

&gt; 目标平台：Windows 10 / 11
&gt; 核心语言：Rust (Edition 2024)

## 1. 设计目标与性能指标
- 静默路由转发延迟：&lt; 10ms
- 弹窗预热唤起延迟：&lt; 30ms
- 守护进程常驻内存：&lt; 12MB</pre>
    `,
  },
  'two-diff': {
    name: 'Cargo.toml 与 Cargo.toml.bak（2 项）',
    path: 'D:\\Project\\Pylaios\\Cargo.toml  +  Cargo.toml.bak',
    wslPath: '/mnt/d/Project/Pylaios/Cargo.toml',
    glyphType: 'brand',
    glyphSvg: '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M16 3h5v5"/><path d="M8 3H3v5"/><path d="M12 22v-8.3a4 4 0 0 0-1.172-2.872L3 3"/><path d="m15 9 6-6"/></svg>',
    badges: [
      { text: '多选 2 项', cls: 'tag-brand' },
      { text: '自动识别 Diff', cls: 'tag-success' },
    ],
    alert: false,
    recommendedIds: ['profile:vscode_diff', 'app:winmerge', 'profile:vscode_reuse', 'app:notepadpp'],
    otherIds: ['app:zed', 'profile:wsl_nvim'],
    previewTag: '文本差异摘要',
    previewHtml: `
      <div class="preview-kv">
        <span class="preview-k">文件 A</span><span class="preview-v mono">Cargo.toml (1.8 KB)</span>
        <span class="preview-k">文件 B</span><span class="preview-v mono">Cargo.toml.bak (1.6 KB)</span>
        <span class="preview-k">规则动作</span><span class="preview-v">pin_picker（置顶对比）</span>
      </div>
      <pre class="preview-code">  [workspace]
  resolver = "2"
- members = ["crates/core"]
+ members = [
+   "crates/core",
+   "crates/discovery",
+   "crates/router",
+ ]</pre>
    `,
  },
  'download-ps1': {
    name: 'install_helper.ps1',
    path: 'C:\\Users\\Admin\\Downloads\\install_helper.ps1',
    wslPath: '/mnt/c/Users/Admin/Downloads/install_helper.ps1',
    glyphType: 'warn',
    glyphSvg: '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/></svg>',
    badges: [
      { text: 'ZoneId = 3', cls: 'tag-warn' },
      { text: '已拦截直跑', cls: 'tag-danger' },
    ],
    alert: true,
    recommendedIds: ['profile:vscode_reuse', 'app:notepadpp', 'app:notepad'],
    otherIds: ['app:zed'],
    previewTag: '安全审查 · 前 10 行',
    previewHtml: `
      <div class="preview-kv">
        <span class="preview-k">NTFS ADS</span><span class="preview-v" style="color:var(--warning);">ZoneId=3 (Internet)</span>
        <span class="preview-k">规则命中</span><span class="preview-v">download-script-guard</span>
        <span class="preview-k">风险动作</span><span class="preview-v">block_warn</span>
      </div>
      <pre class="preview-code"># PowerShell Script (3.1 KB)
Set-ExecutionPolicy Bypass -Scope Process
$url = "https://example.invalid/bin.zip"
Invoke-WebRequest -Uri $url -OutFile $tmp
Expand-Archive $tmp -DestinationPath $env:TEMP</pre>
    `,
  },
  'video-url': {
    name: 'bilibili.com/video/BV1xx411c7mD',
    path: '已自动清洗追踪参数：spm_id_from, vd_source',
    wslPath: 'https://www.bilibili.com/video/BV1xx411c7mD',
    glyphType: 'brand',
    glyphSvg: '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>',
    badges: [
      { text: 'URL 协议', cls: 'tag-brand' },
      { text: '已剔除 2 个追踪参数', cls: 'tag-success' },
    ],
    alert: false,
    recommendedIds: ['profile:mpv_stream', 'profile:browser_personal'],
    otherIds: [],
    previewTag: 'URL 参数清洗对比',
    previewHtml: `
      <div class="preview-kv">
        <span class="preview-k">规则命中</span><span class="preview-v">clean-and-route-video</span>
        <span class="preview-k">规则动作</span><span class="preview-v">filter_picker（仅展示 2 项）</span>
      </div>
      <pre class="preview-code"># 原始链接
https://www.bilibili.com/video/BV1xx411c7mD
  ?spm_id_from=333.1007
  &amp;vd_source=a89f21c0

# 清洗后转发
https://www.bilibili.com/video/BV1xx411c7mD</pre>
    `,
  },
};

let RULES = [
  {
    id: 'repo-markdown-smart',
    name: 'repo-markdown-smart',
    enabled: true,
    profileOnly: 'dev',
    action: 'open',
    actionLabel: '静默打开',
    actionCls: 'tag-brand',
    target: 'VS Code (复用窗口)',
    conds: ['profile: dev', 'ext: md, mdx', 'ancestor: .git / Cargo.toml', 'proc: Code.exe'],
    matchFn: (val, activeProfile) => activeProfile === 'dev' && /\.mdx?$/i.test(val),
    enriched: ['ext: md', 'ancestor: .git', 'running: Code.exe', 'profile: dev'],
    actionDesc: 'open → 静默复用 VS Code 窗口（< 6ms，不渲染弹窗）',
    cmd: (val) => `Code.exe -r "${val}"`,
  },
  {
    id: 'download-script-guard',
    name: 'download-script-guard',
    enabled: true,
    profileOnly: null,
    action: 'block_warn',
    actionLabel: '安全拦截',
    actionCls: 'tag-warn',
    target: '纯文本审查候选',
    conds: ['ext: bat, cmd, ps1, vbs', 'zone_id >= 3'],
    matchFn: (val) => /\.(ps1|bat|cmd|vbs)$/i.test(val),
    enriched: ['ext: ps1', 'Zone.Identifier: 3 (Internet)', 'dir: Downloads'],
    actionDesc: 'block_warn → 阻止直接运行，弹窗警示并置顶编辑器',
    cmd: (val) => `Code.exe -r "${val}"`,
  },
  {
    id: 'large-file-fallback',
    name: 'large-file-fallback',
    enabled: true,
    profileOnly: null,
    action: 'open',
    actionLabel: '静默打开',
    actionCls: 'tag-brand',
    target: 'Klogg',
    conds: ['ext: log, json, csv', 'min_size: 20MB'],
    matchFn: (val) => /\.log/i.test(val) || val.includes('48MB'),
    enriched: ['ext: log', 'size: 48.0 MB (> 20MB)', 'encoding: UTF-8'],
    actionDesc: 'open → 超过大文件阈值，静默转发至 Klogg',
    cmd: (val) => `D:\\Portable\\klogg\\klogg.exe "${val.replace(/\s*\(.*\)$/, '')}"`,
  },
  {
    id: 'two-file-diff',
    name: 'two-file-diff',
    enabled: true,
    profileOnly: null,
    action: 'pin_picker',
    actionLabel: '置顶弹窗',
    actionCls: 'tag-success',
    target: 'VS Code Diff / WinMerge',
    conds: ['file_count == 2', 'mime: text/*'],
    matchFn: (val) => val.includes('+'),
    enriched: ['file_count: 2', 'mime: text/plain'],
    actionDesc: 'pin_picker → 弹出选择器并置顶 Diff 对比预设',
    cmd: () => 'Code.exe --diff "Cargo.toml" "Cargo.toml.bak"',
  },
  {
    id: 'clean-and-route-video',
    name: 'clean-and-route-video',
    enabled: true,
    profileOnly: null,
    action: 'filter_picker',
    actionLabel: '过滤弹窗',
    actionCls: '',
    target: 'mpv 串流 / Edge 个人配置',
    conds: ['host: *.bilibili.com, youtu.be', 'strip: spm_id_from, vd_source, utm_*'],
    matchFn: (val) => /bilibili\.com|youtu\.be|youtube\.com/i.test(val),
    enriched: ['scheme: https', 'host: www.bilibili.com', 'stripped: spm_id_from, vd_source'],
    actionDesc: 'filter_picker → 清洗追踪参数后仅展示 mpv 与 Edge',
    cmd: () => 'mpv.exe --ytdl-format=best "https://www.bilibili.com/video/BV1xx411c7mD"',
  },
];

const PROFILES_META = [
  { id: 'dev', label: '开发模式', desc: '仓库内文档直开 VS Code，支持 WSL 路径与双文件 Diff。' },
  { id: 'daily', label: '日常模式', desc: 'Markdown 优先 Typora，图片与视频优先轻量预览器。' },
  { id: 'present', label: '演示模式', desc: '屏蔽个人工作流预设，所有外链强制使用干净浏览器配置。' },
];

let TRUSTED_DIRS = [
  { dir: 'D:\\Project\\Pylaios', hash: '8f3a91c2…e40b', status: 'trusted' },
  { dir: 'D:\\Project\\uptime', hash: '3c71de09…1a92', status: 'trusted' },
  { dir: 'D:\\Project\\Velt', hash: '91b04fe2…7c11', status: 'changed' },
];

let HISTORY_LIST = [
  { id: 'h1', time: '19:52:14', target: 'D:\\Project\\Pylaios\\DESIGN.md', ext: 'md', app: 'VS Code (复用窗口)', mode: '静默规则', modeCls: 'tag-brand', latency: '5.8 ms', promoted: true },
  { id: 'h2', time: '19:46:02', target: 'D:\\Project\\Velt\\Cargo.toml + Cargo.lock', ext: 'toml', app: 'VS Code Diff 对比', mode: '双文件置顶', modeCls: '', latency: '7.1 ms', promoted: false },
  { id: 'h3', time: '18:31:45', target: 'D:\\Assets\\banner_v2.png', ext: 'png', app: 'ImageGlass', mode: '手动选择', modeCls: '', latency: '6.4 ms', promoted: false },
  { id: 'h4', time: '17:12:09', target: 'https://www.bilibili.com/video/BV1xx…', ext: 'url', app: 'mpv 串流播放', mode: 'URL 清洗分流', modeCls: 'tag-brand', latency: '8.2 ms', promoted: true },
];
let clearedHistoryBackup = null;

let INTEGRATIONS = [
  {
    id: 'win11-ctx',
    title: 'Windows 11 现代一级右键菜单',
    desc: '通过 IExplorerCommand DLL + Sparse MSIX 外部位置包注册，无需展开二级菜单。',
    enabled: true,
    onTag: '已注册 · 正常',
    offTag: '未注册',
    onCls: 'tag-success',
    meta: 'pylaios_shell_ext.dll',
  },
  {
    id: 'hkcu-com',
    title: '原生“打开方式”无侵入接管 (HKCU COM)',
    desc: '在 HKCU 下覆盖 CLSID {e44e9428-…}，弹窗常驻“Windows 原生打开方式”兜底入口。',
    enabled: true,
    onTag: '深度模式已启用',
    offTag: '已回退原生 OpenWith',
    onCls: 'tag-brand',
    meta: '-Embedding',
  },
  {
    id: 'hotkey',
    title: '传统右键菜单与全局快捷键',
    desc: '兼容 Win10 与第三方文件管理器；按下 Alt + O 通过 IShellWindows 抓取当前选中文件。',
    enabled: true,
    onTag: '热键 Alt + O 就绪',
    offTag: '热键已停用',
    onCls: 'tag-success',
    meta: 'IShellWindows',
  },
  {
    id: 'progid',
    title: '绿色软件 ProgId 补全与便携模式',
    desc: '自动在 HKCU 生成规范 ProgId 以便接力 ms-settings:defaultapps；检测到 .portable 自动切换本地目录。',
    enabled: true,
    onTag: '标准安装 · %APPDATA%',
    offTag: '仅内部托管',
    onCls: '',
    meta: 'ms-settings:defaultapps',
  },
];

// Global State
let currentTheme = 'white'; // 'white' | 'liquid-glass'
let memoryMode = 'fast'; // 'fast' | 'low_mem'
let windowPos = 'screen-center';
let autostartEnabled = true;
let currentScenarioKey = 'repo-md';
let currentLayout = 'grid';
let selectedIndex = 0;
let previewOpen = false;
let searchQuery = '';
let pieHoverIndex = 0;
let activeProfile = 'dev';
let incognitoMode = false;
let appSourceFilter = 'all';
let consoleAppSearch = '';
const modifiers = { shift: false, alt: false, ctrl: false };

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => document.querySelectorAll(sel);

let toastTimer = null;
function showToast(msg, latency = '') {
  const el = $('#toast');
  $('#toast-msg').textContent = msg;
  const latEl = $('#toast-latency');
  if (latency) {
    latEl.textContent = latency;
    latEl.style.display = 'inline';
  } else {
    latEl.style.display = 'none';
  }
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('show'), 2800);
}

function escapeHtml(str) {
  return String(str).replace(/[&<>"']/g, (m) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[m]));
}

function highlightText(text, query) {
  const safe = escapeHtml(text);
  const q = query.trim();
  if (!q) return safe;
  const escapedQ = q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return safe.replace(new RegExp(`(${escapedQ})`, 'ig'), '<mark class="hl">$1</mark>');
}

function getAppById(id) {
  return APPS.find((a) => a.id === id);
}

// ============================================================
// Theme & Global Settings Synchronization
// ============================================================
function applyTheme(theme, silent = false) {
  currentTheme = theme;
  const isGlass = theme === 'liquid-glass';
  document.body.classList.toggle('theme-liquid-glass', isGlass);

  $('#workbench-theme-label').textContent = isGlass ? '液态玻璃主题 · Liquid Glass' : '极简纯白主题 · Light';
  $('#quick-theme-text').textContent = isGlass ? '切换极简纯白' : '切换液态玻璃';
  $('#btn-quick-theme').classList.toggle('active', isGlass);

  $$('[data-set-theme]').forEach((card) => {
    card.classList.toggle('active', card.dataset.setTheme === theme);
  });

  const whiteTag = $('#theme-tag-white');
  const glassTag = $('#theme-tag-glass');
  if (whiteTag && glassTag) {
    whiteTag.textContent = isGlass ? '切换' : '使用中';
    whiteTag.className = isGlass ? 'tag' : 'tag tag-brand';
    glassTag.textContent = isGlass ? '使用中' : '切换';
    glassTag.className = isGlass ? 'tag tag-brand' : 'tag';
  }

  if (!silent) {
    showToast(`已切换外观主题为：${isGlass ? '液态玻璃 (Liquid Glass)' : '极简纯白 (Swiss White)'}`);
  }
}

function syncLayoutUI(layout) {
  currentLayout = layout;
  $$('[data-layout]').forEach((b) => b.classList.toggle('active', b.dataset.layout === layout));
  $$('#seg-picker-layout button').forEach((b) => b.classList.toggle('active', b.dataset.val === layout));
  renderPicker();
}

function syncPreviewUI(open) {
  previewOpen = open;
  $('#picker-shell').classList.toggle('with-preview', previewOpen);
  $('#btn-toggle-preview').classList.toggle('active', previewOpen);
  $('#toggle-preview-chip').classList.toggle('active', previewOpen);
  $('#set-quick-preview').checked = previewOpen;
}

function syncMemoryModeUI(mode) {
  memoryMode = mode;
  $$('#seg-memory-mode button').forEach((b) => b.classList.toggle('active', b.dataset.val === mode));
  $('#sidebar-metrics').textContent =
    mode === 'fast' ? 'RAM 26.4 MB · 预热模式' : 'RAM 9.4 MB · 省内存模式';
}

function formatCmd(app, scenario) {
  const tpl = modifiers.alt && app.altCmdTemplate ? app.altCmdTemplate : app.cmdTemplate;
  return tpl
    .replace('{path}', scenario.path)
    .replace('{wsl_path}', scenario.wslPath)
    .replace('{path[0]}', 'D:\\Project\\Pylaios\\Cargo.toml')
    .replace('{path[1]}', 'D:\\Project\\Pylaios\\Cargo.toml.bak')
    .replace('{clean_url}', 'https://www.bilibili.com/video/BV1xx411c7mD');
}

function getFilteredApps() {
  const sc = SCENARIOS[currentScenarioKey];
  const rec = sc.recommendedIds.map(getAppById).filter((a) => a && a.visible);
  const oth = sc.otherIds.map(getAppById).filter((a) => a && a.visible);
  const q = searchQuery.trim().toLowerCase();

  if (!q) {
    return { recommended: rec, others: oth, all: [...rec, ...oth] };
  }

  const match = (app) =>
    app.name.toLowerCase().includes(q) ||
    app.preset.toLowerCase().includes(q) ||
    app.pinyin.toLowerCase().includes(q) ||
    app.aliases.toLowerCase().includes(q) ||
    app.source.toLowerCase().includes(q);

  const fRec = rec.filter(match);
  const fOth = oth.filter(match);
  return { recommended: fRec, others: fOth, all: [...fRec, ...fOth] };
}

function triggerLaunch(app, forceAlways = false) {
  const sc = SCENARIOS[currentScenarioKey];
  const always = forceAlways || modifiers.ctrl || $('#always-open-check').checked;
  const cmd = formatCmd(app, sc);
  const presetName = modifiers.alt && app.altPreset ? `${app.name} · ${app.altPreset}` : app.name;
  const modeText = always ? '（已写入托管始终打开）' : '';
  showToast(`已启动 ${presetName}${modeText} → ${cmd}`, '5.9 ms');
}

function updateModifierUI() {
  $('#mod-shift').classList.toggle('mod-active', modifiers.shift);
  $('#mod-alt').classList.toggle('mod-active', modifiers.alt);
  $('#mod-ctrl').classList.toggle('mod-active', modifiers.ctrl);

  const strip = $('#modifier-strip');
  const activeMsgs = [];
  if (modifiers.shift) activeMsgs.push('Shift：强制跳过静默规则并展开选择器');
  if (modifiers.alt) activeMsgs.push('Alt：已切换为次级编辑预设');
  if (modifiers.ctrl) activeMsgs.push('Ctrl：确认后将写入托管“始终打开”规则');

  strip.classList.toggle('visible', activeMsgs.length > 0);
  $('#modifier-strip-text').textContent = activeMsgs.join(' · ');
  $('#always-toggle-label').classList.toggle('highlight', modifiers.ctrl);
}

// ============================================================
// Render Picker
// ============================================================
function renderPicker() {
  const sc = SCENARIOS[currentScenarioKey];
  const glyphEl = $('#ctx-glyph');
  glyphEl.className = 'file-glyph' + (sc.glyphType !== 'default' ? ` ${sc.glyphType}` : '');
  glyphEl.innerHTML = sc.glyphSvg;

  $('#ctx-name').textContent = sc.name;
  $('#ctx-path').textContent = sc.path;
  $('#ctx-badges').innerHTML = sc.badges.map((b) => `<span class="tag ${b.cls}">${b.text}</span>`).join('');

  $('#picker-alert').classList.toggle('visible', sc.alert);
  $('#preview-type-tag').textContent = sc.previewTag;
  $('#preview-content').innerHTML = sc.previewHtml;
  $('#picker-search-wrap').style.display = currentLayout === 'pie' ? 'none' : 'flex';
  $('#picker-search-clear').classList.toggle('visible', searchQuery.length > 0);

  updateModifierUI();

  const { recommended, others, all } = getFilteredApps();
  if (selectedIndex >= all.length) selectedIndex = 0;

  const body = $('#picker-body');

  if (all.length === 0) {
    body.innerHTML = `
      <div class="empty-state">
        未匹配到包含 “<strong style="color:var(--text-primary);">${escapeHtml(searchQuery)}</strong>” 的应用，按 <kbd>Esc</kbd> 清空搜索
      </div>
    `;
    return;
  }

  if (currentLayout === 'grid') {
    let idx = 0;
    const renderCards = (list, isRec) =>
      list
        .map((app) => {
          const i = idx++;
          const hotkey = i < 9 ? `<span class="app-hotkey">${i + 1}</span>` : '';
          const pin = isRec ? `<span class="app-pin-dot" title="智能推荐"></span>` : '';
          const subLabel = modifiers.alt && app.altPreset ? app.altPreset : app.preset;
          return `
            <button class="app-card ${i === selectedIndex ? 'selected' : ''}" data-app-idx="${i}">
              ${hotkey}
              ${pin}
              <div class="app-icon" style="background:${app.bg};color:${app.fg};">${APP_ICONS[app.icon]}</div>
              <div class="app-name">${highlightText(app.name, searchQuery)}</div>
              <div class="app-sub" style="${modifiers.alt ? 'color:var(--brand);font-weight:500;' : ''}">${highlightText(subLabel, searchQuery)}</div>
            </button>
          `;
        })
        .join('');

    let html = '';
    if (recommended.length) {
      html += `<div class="section-heading"><span>${modifiers.alt ? '次级编辑预设' : '智能推荐'}</span><span>按 1–${Math.min(9, all.length)} 直达</span></div>`;
      html += `<div class="app-grid">${renderCards(recommended, true)}</div>`;
    }
    if (others.length) {
      html += `<div class="section-heading" style="margin-top:14px;"><span>全部已索引应用</span><span>${others.length} 项</span></div>`;
      html += `<div class="app-grid">${renderCards(others, false)}</div>`;
    }
    body.innerHTML = html;
  } else if (currentLayout === 'list') {
    const rows = all
      .map((app, i) => {
        const hotkey = i < 9 ? `<kbd>${i + 1}</kbd>` : '';
        const subLabel = modifiers.alt && app.altPreset ? app.altPreset : app.preset;
        return `
          <button class="app-row ${i === selectedIndex ? 'selected' : ''}" data-app-idx="${i}">
            <div class="app-icon app-icon-sm" style="background:${app.bg};color:${app.fg};">${APP_ICONS[app.icon]}</div>
            <div class="app-row-info">
              <div class="app-row-top">
                <span class="app-row-name">${highlightText(app.name, searchQuery)}</span>
                <span class="tag ${modifiers.alt ? 'tag-brand' : ''}">${highlightText(subLabel, searchQuery)}</span>
              </div>
              <div class="app-row-path">${escapeHtml(app.path)}</div>
            </div>
            <div class="app-row-right">
              <span class="tag">${app.source}</span>
              ${hotkey}
            </div>
          </button>
        `;
      })
      .join('');

    const activeApp = all[selectedIndex] || all[0];
    body.innerHTML = `
      <div class="app-list">${rows}</div>
      <div class="cmd-preview-bar">
        <span class="cmd-label">CMD</span>
        <span>${escapeHtml(formatCmd(activeApp, sc))}</span>
      </div>
    `;
  } else if (currentLayout === 'pie') {
    renderPieMenu(body, all.slice(0, 6));
  }

  body.querySelectorAll('[data-app-idx]').forEach((btn) => {
    const i = Number(btn.dataset.appIdx);
    btn.addEventListener('mouseenter', () => {
      if (currentLayout === 'list' && selectedIndex !== i) {
        selectedIndex = i;
        updateListSelection(all, sc);
      }
    });
    btn.addEventListener('click', (e) => {
      selectedIndex = i;
      triggerLaunch(all[i], e.ctrlKey);
    });
  });
}

function updateListSelection(all, sc) {
  const body = $('#picker-body');
  body.querySelectorAll('.app-row').forEach((row, idx) => {
    row.classList.toggle('selected', idx === selectedIndex);
  });
  const cmdSpan = body.querySelector('.cmd-preview-bar span:last-child');
  if (cmdSpan && all[selectedIndex]) {
    cmdSpan.textContent = formatCmd(all[selectedIndex], sc);
  }
}

function renderPieMenu(container, items) {
  const count = Math.max(items.length, 2);
  const cx = 178;
  const cy = 178;
  const rOuter = 156;
  const rInner = 62;
  const rLabel = 112;
  const gap = 0.032;

  if (pieHoverIndex >= items.length) pieHoverIndex = 0;

  let paths = '';
  let nodes = '';
  const midAngles = [];

  items.forEach((app, i) => {
    const startAngle = (i * 2 * Math.PI) / count - Math.PI / 2 + gap / 2;
    const endAngle = ((i + 1) * 2 * Math.PI) / count - Math.PI / 2 - gap / 2;
    const midAngle = (startAngle + endAngle) / 2;
    midAngles.push(midAngle);

    const x1 = cx + rOuter * Math.cos(startAngle);
    const y1 = cy + rOuter * Math.sin(startAngle);
    const x2 = cx + rOuter * Math.cos(endAngle);
    const y2 = cy + rOuter * Math.sin(endAngle);
    const x3 = cx + rInner * Math.cos(endAngle);
    const y3 = cy + rInner * Math.sin(endAngle);
    const x4 = cx + rInner * Math.cos(startAngle);
    const y4 = cy + rInner * Math.sin(startAngle);
    const largeArc = endAngle - startAngle > Math.PI ? 1 : 0;

    const d = [
      `M ${x1} ${y1}`,
      `A ${rOuter} ${rOuter} 0 ${largeArc} 1 ${x2} ${y2}`,
      `L ${x3} ${y3}`,
      `A ${rInner} ${rInner} 0 ${largeArc} 0 ${x4} ${y4}`,
      'Z',
    ].join(' ');

    paths += `<path class="pie-slice ${i === pieHoverIndex ? 'active' : ''}" data-pie-idx="${i}" d="${d}" />`;

    const lx = cx + rLabel * Math.cos(midAngle);
    const ly = cy + rLabel * Math.sin(midAngle);
    nodes += `
      <div class="pie-node" style="left:${lx}px;top:${ly}px;">
        <div class="app-icon app-icon-sm" style="background:${app.bg};color:${app.fg};">${APP_ICONS[app.icon]}</div>
        <span class="pie-node-label">${app.name}</span>
      </div>
    `;
  });

  const activeApp = items[pieHoverIndex] || items[0];
  const pAngle = midAngles[pieHoverIndex] || 0;
  const px = cx + 62 * Math.cos(pAngle);
  const py = cy + 62 * Math.sin(pAngle);

  container.innerHTML = `
    <div class="pie-container">
      <div class="pie-canvas">
        <svg class="pie-svg" viewBox="0 0 356 356">
          ${paths}
          <line class="pie-pointer" id="pie-pointer" x1="${cx}" y1="${cy}" x2="${px}" y2="${py}" />
        </svg>
        ${nodes}
        <div class="pie-center">
          <div class="app-icon app-icon-sm" id="pie-center-icon" style="background:${activeApp.bg};color:${activeApp.fg};width:28px;height:28px;">${APP_ICONS[activeApp.icon]}</div>
          <div class="pie-center-name" id="pie-center-name">${activeApp.name}</div>
          <div class="pie-center-sub" id="pie-center-sub">${modifiers.alt && activeApp.altPreset ? activeApp.altPreset : activeApp.preset}</div>
        </div>
      </div>
      <div class="pie-hint">滑过扇区即指即开 · 当前悬停项对应快捷键 <kbd>${pieHoverIndex + 1}</kbd></div>
    </div>
  `;

  container.querySelectorAll('.pie-slice').forEach((slice) => {
    const idx = Number(slice.dataset.pieIdx);
    slice.addEventListener('mouseenter', () => {
      pieHoverIndex = idx;
      container.querySelectorAll('.pie-slice').forEach((s, j) => s.classList.toggle('active', j === idx));
      const app = items[idx];
      const iconEl = $('#pie-center-icon');
      iconEl.style.background = app.bg;
      iconEl.style.color = app.fg;
      iconEl.innerHTML = APP_ICONS[app.icon];
      $('#pie-center-name').textContent = app.name;
      $('#pie-center-sub').textContent = modifiers.alt && app.altPreset ? app.altPreset : app.preset;
      const a = midAngles[idx];
      $('#pie-pointer').setAttribute('x2', cx + 62 * Math.cos(a));
      $('#pie-pointer').setAttribute('y2', cy + 62 * Math.sin(a));
    });
    slice.addEventListener('click', () => triggerLaunch(items[idx]));
  });
}

// ============================================================
// Slide-Over Drawer Helpers
// ============================================================
function openDrawer(title, bodyHtml, footerHtml) {
  $('#drawer-title').textContent = title;
  $('#drawer-body').innerHTML = bodyHtml;
  $('#drawer-footer').innerHTML = footerHtml;
  $('#drawer-backdrop').classList.add('open');
  $('#console-drawer').classList.add('open');
  $('#console-drawer').setAttribute('aria-hidden', 'false');
}

function closeDrawer() {
  $('#drawer-backdrop').classList.remove('open');
  $('#console-drawer').classList.remove('open');
  $('#console-drawer').setAttribute('aria-hidden', 'true');
}

function openTomlDrawer() {
  openDrawer(
    '实时 config.toml 预览 (toml_edit)',
    `<pre class="preview-code" style="font-size:11.5px;white-space:pre-wrap;">${escapeHtml(generateTomlPreview())}</pre>`,
    `<button class="btn btn-primary" id="drawer-copy-toml">复制 TOML</button>`
  );
  $('#drawer-copy-toml').addEventListener('click', () => {
    showToast('已复制当前 config.toml 内容');
    closeDrawer();
  });
}

// ============================================================
// Render Console Pages
// ============================================================
function renderConsoleApps() {
  const tbody = $('#console-apps-tbody');
  const q = consoleAppSearch.trim().toLowerCase();

  const filtered = APPS.filter((app) => {
    const matchSource = appSourceFilter === 'all' || app.source === appSourceFilter;
    const matchQ =
      !q ||
      app.name.toLowerCase().includes(q) ||
      app.path.toLowerCase().includes(q) ||
      app.aliases.toLowerCase().includes(q);
    return matchSource && matchQ;
  });

  if (!filtered.length) {
    tbody.innerHTML = `<tr><td colspan="5"><div class="empty-state">没有符合筛选条件的应用</div></td></tr>`;
    return;
  }

  tbody.innerHTML = filtered
    .map(
      (app) => `
    <tr>
      <td>
        <div style="display:flex;align-items:center;gap:10px;">
          <div class="app-icon app-icon-sm" style="background:${app.bg};color:${app.fg};">${APP_ICONS[app.icon]}</div>
          <div>
            <div style="font-weight:600;">${escapeHtml(app.name)}</div>
            <div style="font-size:11px;color:var(--text-tertiary);">${escapeHtml(app.aliases)}</div>
          </div>
        </div>
      </td>
      <td><span class="tag">${app.source}</span></td>
      <td class="mono" style="color:var(--text-secondary);max-width:260px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;" title="${escapeHtml(app.path)}">${escapeHtml(app.path)}</td>
      <td><span class="tag">${app.profiles} 个预设</span></td>
      <td style="text-align:right;">
        <div style="display:inline-flex;align-items:center;gap:10px;">
          <button class="btn btn-sm" data-edit-app="${app.id}">配置预设</button>
          <label class="switch" title="是否在弹窗中显示">
            <input type="checkbox" data-toggle-app="${app.id}" ${app.visible ? 'checked' : ''} />
            <span class="slider"></span>
          </label>
        </div>
      </td>
    </tr>
  `
    )
    .join('');

  tbody.querySelectorAll('[data-toggle-app]').forEach((input) => {
    input.addEventListener('change', () => {
      const app = getAppById(input.dataset.toggleApp);
      if (app) {
        app.visible = input.checked;
        renderPicker();
        showToast(`${app.name} 已${app.visible ? '恢复在弹窗显示' : '隐藏（加入弹窗黑名单）'}`);
      }
    });
  });

  tbody.querySelectorAll('[data-edit-app]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const app = getAppById(btn.dataset.editApp);
      if (!app) return;
      openDrawer(
        `配置启动预设 · ${app.name}`,
        `
          <div class="form-field">
            <label class="form-label">搜索别名（逗号分隔，支持拼音）</label>
            <input class="form-input" id="edit-app-aliases" value="${escapeHtml(app.aliases)}" />
          </div>
          <div class="form-field">
            <label class="form-label">默认启动命令行模板</label>
            <input class="form-input mono" id="edit-app-cmd" value="${escapeHtml(app.cmdTemplate)}" />
          </div>
          <div class="form-field">
            <label class="form-label">工作目录 (cwd)</label>
            <input class="form-input mono" id="edit-app-cwd" value="${escapeHtml(app.cwd)}" />
          </div>
          <div class="form-field">
            <label class="form-label">可用模板变量</label>
            <div style="display:flex;flex-wrap:wrap;gap:5px;">
              <span class="tag mono">{path}</span><span class="tag mono">{dir}</span><span class="tag mono">{git_root}</span><span class="tag mono">{wsl_path}</span><span class="tag mono">{path[0]}</span>
            </div>
          </div>
        `,
        `
          <button class="btn" id="drawer-cancel">取消</button>
          <button class="btn btn-primary" id="drawer-save-app">保存并写回配置</button>
        `
      );
      $('#drawer-cancel').addEventListener('click', closeDrawer);
      $('#drawer-save-app').addEventListener('click', () => {
        app.aliases = $('#edit-app-aliases').value.trim();
        app.cmdTemplate = $('#edit-app-cmd').value.trim();
        app.cwd = $('#edit-app-cwd').value.trim();
        closeDrawer();
        renderConsoleApps();
        renderPicker();
        showToast(`已更新 ${app.name} 的启动预设并同步至 config.toml`);
      });
    });
  });
}

function renderConsoleRules(matchedRuleId = null) {
  $('#nav-rules-count').textContent = RULES.length;
  $('#rules-profile-indicator').textContent = activeProfile;
  const container = $('#console-rules-list');

  container.innerHTML = RULES.map(
    (r, idx) => `
    <div class="rule-card ${!r.enabled ? 'disabled-rule' : ''} ${r.id === matchedRuleId ? 'matched' : ''}">
      <div class="rule-card-top">
        <div class="rule-name">
          <span class="mono" style="color:var(--text-tertiary);font-size:11px;">#${idx + 1}</span>
          <span>${escapeHtml(r.name)}</span>
          <span class="tag ${r.actionCls}">${r.actionLabel}</span>
          <span style="font-size:12px;font-weight:500;color:var(--text-secondary);">→ ${escapeHtml(r.target)}</span>
        </div>
        <div class="rule-actions">
          <button class="btn-icon" data-move-rule="${idx}" data-dir="-1" title="上移优先级" ${idx === 0 ? 'disabled' : ''}>
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="m18 15-6-6-6 6"/></svg>
          </button>
          <button class="btn-icon" data-move-rule="${idx}" data-dir="1" title="下移优先级" ${idx === RULES.length - 1 ? 'disabled' : ''}>
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="m6 9 6 6 6-6"/></svg>
          </button>
          <label class="switch" style="margin-left:4px;">
            <input type="checkbox" data-toggle-rule="${r.id}" ${r.enabled ? 'checked' : ''} />
            <span class="slider"></span>
          </label>
        </div>
      </div>
      <div class="rule-conds">
        ${r.conds.map((c) => `<span class="tag mono">${escapeHtml(c)}</span>`).join('')}
      </div>
    </div>
  `
  ).join('');

  container.querySelectorAll('[data-toggle-rule]').forEach((chk) => {
    chk.addEventListener('change', () => {
      const rule = RULES.find((x) => x.id === chk.dataset.toggleRule);
      if (rule) {
        rule.enabled = chk.checked;
        runRuleTester($('#rule-tester-input').value);
        showToast(`规则 ${rule.name} 已${rule.enabled ? '启用' : '停用'}`);
      }
    });
  });

  container.querySelectorAll('[data-move-rule]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const i = Number(btn.dataset.moveRule);
      const dir = Number(btn.dataset.dir);
      const j = i + dir;
      if (j < 0 || j >= RULES.length) return;
      [RULES[i], RULES[j]] = [RULES[j], RULES[i]];
      runRuleTester($('#rule-tester-input').value);
    });
  });
}

function runRuleTester(rawInput) {
  const val = (rawInput || '').trim();
  const resEl = $('#rule-tester-result');

  const hit = RULES.find((r) => r.enabled && r.matchFn(val, activeProfile));
  renderConsoleRules(hit ? hit.id : null);

  if (hit) {
    resEl.innerHTML = `
      <div style="display:flex;align-items:center;justify-content:space-between;">
        <strong>命中规则：${escapeHtml(hit.name)}</strong>
        <span class="tag tag-success">已匹配</span>
      </div>
      <div style="display:flex;flex-wrap:wrap;gap:5px;">
        ${hit.enriched.map((e) => `<span class="tag mono">${escapeHtml(e)}</span>`).join('')}
      </div>
      <div style="color:var(--text-secondary);">${escapeHtml(hit.actionDesc)}</div>
      <div class="cmd-preview-bar" style="margin-top:2px;">
        <span class="cmd-label">CMD</span>
        <span>${escapeHtml(hit.cmd(val))}</span>
      </div>
    `;
  } else {
    const profileNote =
      activeProfile !== 'dev' && /\.mdx?$/i.test(val)
        ? `当前场景为 ${activeProfile}，已跳过仅限 dev 场景的规则`
        : '未命中已启用的静态规则，回退至历史频次智能排序';
    resEl.innerHTML = `
      <div style="display:flex;align-items:center;justify-content:space-between;">
        <strong>命中规则：默认选择器（无拦截）</strong>
        <span class="tag">回退</span>
      </div>
      <div style="color:var(--text-secondary);">${profileNote}</div>
      <div class="cmd-preview-bar" style="margin-top:2px;">
        <span class="cmd-label">CMD</span>
        <span>pylaios.exe --picker "${escapeHtml(val || 'target')}"</span>
      </div>
    `;
  }
}

function renderProfilesPage() {
  const grid = $('#profiles-cards-grid');
  grid.innerHTML = PROFILES_META.map((p) => {
    const isAct = p.id === activeProfile;
    return `
      <div class="int-card ${isAct ? 'active-profile-card' : ''}">
        <div class="int-card-head">
          <div>
            <div class="int-title">${p.label} (${p.id})</div>
            <div class="int-desc">${p.desc}</div>
          </div>
          ${isAct ? '<span class="tag tag-success">当前激活</span>' : ''}
        </div>
        <button class="btn btn-sm ${isAct ? '' : 'btn-primary'}" data-set-profile="${p.id}" ${isAct ? 'disabled' : ''}>
          ${isAct ? '已激活' : '切换至此场景'}
        </button>
      </div>
    `;
  }).join('');

  grid.querySelectorAll('[data-set-profile]').forEach((btn) => {
    btn.addEventListener('click', () => {
      activeProfile = btn.dataset.setProfile;
      const meta = PROFILES_META.find((p) => p.id === activeProfile);
      $('#sidebar-profile-tag').textContent = meta.label;
      renderProfilesPage();
      runRuleTester($('#rule-tester-input').value);
      showToast(`已切换当前激活场景为：${meta.label} (${activeProfile})`);
    });
  });

  const tbody = $('#trusted-dirs-tbody');
  tbody.innerHTML = TRUSTED_DIRS.map(
    (d, i) => `
    <tr>
      <td class="mono">${escapeHtml(d.dir)}</td>
      <td class="mono" style="color:var(--text-tertiary);">${d.hash}</td>
      <td>
        ${
          d.status === 'trusted'
            ? '<span class="tag tag-success">哈希一致 · 已信任</span>'
            : '<span class="tag tag-warn">文件已变动 · 待重新确认</span>'
        }
      </td>
      <td style="text-align:right;">
        ${
          d.status === 'trusted'
            ? `<button class="btn btn-sm btn-danger-outline" data-dir-action="revoke" data-idx="${i}">撤销信任</button>`
            : `<button class="btn btn-sm btn-primary" data-dir-action="approve" data-idx="${i}">核验并信任</button>`
        }
      </td>
    </tr>
  `
  ).join('');

  tbody.querySelectorAll('[data-dir-action]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const idx = Number(btn.dataset.idx);
      const act = btn.dataset.dirAction;
      if (act === 'approve') {
        TRUSTED_DIRS[idx].status = 'trusted';
        showToast(`已核验 SHA256 并重新信任 ${TRUSTED_DIRS[idx].dir}`);
      } else {
        TRUSTED_DIRS[idx].status = 'changed';
        showToast(`已撤销 ${TRUSTED_DIRS[idx].dir} 的局部配置信任`);
      }
      renderProfilesPage();
    });
  });
}

function renderHistoryPage() {
  $('#nav-history-count').textContent = HISTORY_LIST.length;
  const wrap = $('#history-table-wrap');

  if (!HISTORY_LIST.length) {
    wrap.innerHTML = `
      <div class="empty-state">
        暂无本地打开记录
        ${clearedHistoryBackup ? '<div style="margin-top:10px;"><button class="btn btn-sm" id="btn-undo-clear">撤销清空</button></div>' : ''}
      </div>
    `;
    const undoBtn = $('#btn-undo-clear');
    if (undoBtn) {
      undoBtn.addEventListener('click', () => {
        HISTORY_LIST = clearedHistoryBackup;
        clearedHistoryBackup = null;
        renderHistoryPage();
        showToast('已恢复打开历史记录');
      });
    }
    return;
  }

  wrap.innerHTML = `
    <table class="data-table">
      <thead>
        <tr>
          <th>时间</th>
          <th>目标文件 / URL</th>
          <th>执行应用 / 预设</th>
          <th>路由方式</th>
          <th>耗时</th>
          <th style="text-align:right;">操作</th>
        </tr>
      </thead>
      <tbody>
        ${HISTORY_LIST.map(
          (h, i) => `
          <tr>
            <td class="mono" style="color:var(--text-tertiary);">${h.time}</td>
            <td class="mono">${escapeHtml(h.target)}</td>
            <td><strong>${escapeHtml(h.app)}</strong></td>
            <td><span class="tag ${h.modeCls}">${h.mode}</span></td>
            <td class="mono" style="color:var(--success);">${h.latency}</td>
            <td style="text-align:right;">
              ${
                h.promoted
                  ? '<span class="tag">已托管</span>'
                  : `<button class="btn btn-sm" data-promote="${i}">提升为规则</button>`
              }
            </td>
          </tr>
        `
        ).join('')}
      </tbody>
    </table>
  `;

  wrap.querySelectorAll('[data-promote]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const item = HISTORY_LIST[Number(btn.dataset.promote)];
      item.promoted = true;
      RULES.unshift({
        id: `auto-${item.ext}-${Date.now()}`,
        name: `auto-${item.ext}-open`,
        enabled: true,
        profileOnly: null,
        action: 'open',
        actionLabel: '静默打开',
        actionCls: 'tag-brand',
        target: item.app,
        conds: [`ext: ${item.ext}`, 'source: history-promote'],
        matchFn: (val) => val.toLowerCase().endsWith(`.${item.ext}`),
        enriched: [`ext: ${item.ext}`, '来源: 历史一键提升'],
        actionDesc: `open → 静默打开 ${item.app}`,
        cmd: (val) => `${item.app} "${val}"`,
      });
      renderHistoryPage();
      runRuleTester($('#rule-tester-input').value);
      showToast(`已为 .${item.ext} 创建托管规则并置顶至路由中心`);
    });
  });
}

function renderIntegrationPage() {
  const grid = $('#integration-cards-grid');
  grid.innerHTML = INTEGRATIONS.map(
    (item) => `
    <div class="int-card">
      <div class="int-card-head">
        <div>
          <div class="int-title">${item.title}</div>
          <div class="int-desc">${item.desc}</div>
        </div>
        <label class="switch">
          <input type="checkbox" data-int-toggle="${item.id}" ${item.enabled ? 'checked' : ''} />
          <span class="slider"></span>
        </label>
      </div>
      <div style="display:flex;justify-content:space-between;align-items:center;">
        <span class="tag ${item.enabled ? item.onCls : ''}">${item.enabled ? item.onTag : item.offTag}</span>
        <span class="mono" style="color:var(--text-tertiary);">${item.meta}</span>
      </div>
    </div>
  `
  ).join('');

  grid.querySelectorAll('[data-int-toggle]').forEach((chk) => {
    chk.addEventListener('change', () => {
      const target = INTEGRATIONS.find((x) => x.id === chk.dataset.intToggle);
      if (target) {
        target.enabled = chk.checked;
        renderIntegrationPage();
        showToast(`${target.title} 已${target.enabled ? '开启' : '关闭'}`);
      }
    });
  });
}

function generateTomlPreview() {
  const lines = [
    '[general]',
    `theme = "${currentTheme === 'liquid-glass' ? 'liquid_glass' : 'swiss_white'}"`,
    `active_profile = "${activeProfile}"`,
    `memory_mode = "${memoryMode}"`,
    `picker_layout = "${currentLayout}"`,
    `window_position = "${windowPos}"`,
    `enable_quick_preview = ${previewOpen}`,
    `autostart = ${autostartEnabled}`,
    `incognito = ${incognitoMode}`,
    'hotkey = "Alt+O"',
    '',
  ];
  RULES.forEach((r) => {
    lines.push('[[rules]]');
    lines.push(`name = "${r.name}"`);
    lines.push(`enabled = ${r.enabled}`);
    if (r.profileOnly) lines.push(`when_profile = ["${r.profileOnly}"]`);
    lines.push(`action = "${r.action}"`);
    lines.push(`target = "${r.target}"`);
    lines.push('');
  });
  return lines.join('\n');
}

// ============================================================
// Event Bindings
// ============================================================
function init() {
  // Workbench tabs
  $$('.mode-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      const target = tab.dataset.stage;
      $$('.mode-tab').forEach((t) => {
        t.classList.toggle('active', t === tab);
        t.setAttribute('aria-selected', t === tab ? 'true' : 'false');
      });
      $$('.stage-view').forEach((v) => v.classList.toggle('active', v.id === `stage-${target}`));
    });
  });

  // Top quick theme toggle
  $('#btn-quick-theme').addEventListener('click', () => {
    applyTheme(currentTheme === 'white' ? 'liquid-glass' : 'white');
  });

  // Wallpaper background toggle
  $('#btn-toggle-wallpaper').addEventListener('click', (e) => {
    const on = document.body.classList.toggle('stage-wallpaper');
    e.currentTarget.classList.toggle('active', on);
  });

  // Scenario buttons
  $$('[data-scenario]').forEach((btn) => {
    btn.addEventListener('click', () => {
      currentScenarioKey = btn.dataset.scenario;
      selectedIndex = 0;
      $$('[data-scenario]').forEach((b) => b.classList.toggle('active', b === btn));
      renderPicker();
    });
  });

  // Layout buttons
  $$('[data-layout]').forEach((btn) => {
    btn.addEventListener('click', () => syncLayoutUI(btn.dataset.layout));
  });

  // Modifier simulated toggle buttons
  ['shift', 'alt', 'ctrl'].forEach((m) => {
    $(`#mod-${m}`).addEventListener('click', () => {
      modifiers[m] = !modifiers[m];
      renderPicker();
    });
  });

  // Preview toggles
  const togglePreview = () => syncPreviewUI(!previewOpen);
  $('#btn-toggle-preview').addEventListener('click', togglePreview);
  $('#toggle-preview-chip').addEventListener('click', togglePreview);

  // Search box & clear
  $('#picker-search').addEventListener('input', (e) => {
    searchQuery = e.target.value;
    selectedIndex = 0;
    renderPicker();
  });
  $('#picker-search-clear').addEventListener('click', () => {
    searchQuery = '';
    $('#picker-search').value = '';
    selectedIndex = 0;
    renderPicker();
    $('#picker-search').focus();
  });

  // Micro commands & Native fallback
  $$('[data-micro]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const sc = SCENARIOS[currentScenarioKey];
      const map = {
        'copy-path': `已复制路径：${sc.path}`,
        'open-wt': '已在 Windows Terminal 中打开所在目录',
        sha256: 'SHA256: 8f3a91c2b7e40b… (已复制)',
      };
      showToast(map[btn.dataset.micro], '1.2 ms');
    });
  });
  $('#btn-native-fallback').addEventListener('click', () => {
    showToast('已临时绕开 HKCU 接管，正在唤起 Windows 原生 OpenWith.exe', '11.4 ms');
  });

  // Keyboard flow inside Picker
  document.addEventListener('keydown', (e) => {
    if (!$('#stage-picker').classList.contains('active')) return;
    const isInput = document.activeElement === $('#picker-search');

    if (e.key === 'Escape') {
      if (searchQuery) {
        searchQuery = '';
        $('#picker-search').value = '';
        selectedIndex = 0;
        renderPicker();
      }
      return;
    }

    if (e.code === 'Space' && !isInput) {
      e.preventDefault();
      togglePreview();
      return;
    }

    const { all } = getFilteredApps();
    if (!all.length) return;

    if (!isInput && e.key >= '1' && e.key <= '9') {
      const idx = Number(e.key) - 1;
      if (all[idx]) {
        e.preventDefault();
        selectedIndex = idx;
        renderPicker();
        triggerLaunch(all[idx], e.ctrlKey);
      }
      return;
    }

    if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
      e.preventDefault();
      selectedIndex = (selectedIndex + 1) % all.length;
      renderPicker();
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
      e.preventDefault();
      selectedIndex = (selectedIndex - 1 + all.length) % all.length;
      renderPicker();
    } else if (e.key === 'Enter' && all[selectedIndex]) {
      e.preventDefault();
      triggerLaunch(all[selectedIndex], e.ctrlKey);
    }
  });

  // Console Sidebar Navigation
  $$('.console-sidebar .nav-item').forEach((item) => {
    item.addEventListener('click', () => {
      const page = item.dataset.page;
      closeDrawer();
      $$('.console-sidebar .nav-item').forEach((n) => n.classList.toggle('active', n === item));
      $$('.console-page').forEach((p) => p.classList.toggle('active', p.id === `page-${page}`));
    });
  });

  $('#btn-win-close').addEventListener('click', () => {
    showToast('管理后台窗口已模拟销毁，GPU 与界面内存已释放');
  });

  // Drawer Close
  $('#drawer-close').addEventListener('click', closeDrawer);
  $('#drawer-backdrop').addEventListener('click', closeDrawer);

  // Apps Filter & Search
  $$('#app-source-filters .chip-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      appSourceFilter = btn.dataset.source;
      $$('#app-source-filters .chip-btn').forEach((b) => b.classList.toggle('active', b === btn));
      renderConsoleApps();
    });
  });
  $('#console-app-search').addEventListener('input', (e) => {
    consoleAppSearch = e.target.value;
    renderConsoleApps();
  });

  // Add Green Dir Drawer
  $('#btn-add-dir').addEventListener('click', () => {
    openDrawer(
      '添加自定义绿色软件目录',
      `
        <div class="form-field">
          <label class="form-label">目录绝对路径</label>
          <input class="form-input mono" id="new-dir-path" value="D:\\Software\\Portable" />
        </div>
        <div class="form-field">
          <label class="form-label">最大递归扫描深度</label>
          <input class="form-input" id="new-dir-depth" type="number" min="1" max="5" value="2" />
        </div>
        <div style="font-size:12px;color:var(--text-tertiary);">自动应用噪音过滤正则，忽略 unins*.exe / update*.exe / crashpad*。</div>
      `,
      `
        <button class="btn" id="drawer-cancel">取消</button>
        <button class="btn btn-primary" id="drawer-add-dir-ok">添加并增量扫描</button>
      `
    );
    $('#drawer-cancel').addEventListener('click', closeDrawer);
    $('#drawer-add-dir-ok').addEventListener('click', () => {
      const p = $('#new-dir-path').value.trim();
      closeDrawer();
      showToast(`已添加监听目录 ${p} 并触发防抖增量扫描`, '42 ms');
    });
  });

  $('#btn-rebuild-index').addEventListener('click', () => {
    showToast('全机多源增量扫描完成：142 个应用，图标缓存命中率 100%', '186 ms');
  });

  // View config.toml Drawer (from Rules or Settings)
  $('#btn-open-toml').addEventListener('click', openTomlDrawer);
  $('#btn-settings-toml').addEventListener('click', openTomlDrawer);

  // New Rule Drawer
  $('#btn-new-rule').addEventListener('click', () => {
    openDrawer(
      '新建路由规则',
      `
        <div class="form-field">
          <label class="form-label">规则名称</label>
          <input class="form-input mono" id="nr-name" value="json-fast-open" />
        </div>
        <div class="form-field">
          <label class="form-label">匹配扩展名（不含点号）</label>
          <input class="form-input mono" id="nr-ext" value="json" />
        </div>
        <div class="form-field">
          <label class="form-label">执行动作</label>
          <select class="form-input" id="nr-action">
            <option value="open">open（静默打开）</option>
            <option value="pin_picker">pin_picker（置顶弹窗）</option>
            <option value="filter_picker">filter_picker（过滤弹窗）</option>
            <option value="block_warn">block_warn（安全拦截）</option>
          </select>
        </div>
        <div class="form-field">
          <label class="form-label">目标应用 / 预设</label>
          <input class="form-input" id="nr-target" value="VS Code (复用窗口)" />
        </div>
      `,
      `
        <button class="btn" id="drawer-cancel">取消</button>
        <button class="btn btn-primary" id="drawer-create-rule">创建规则</button>
      `
    );
    $('#drawer-cancel').addEventListener('click', closeDrawer);
    $('#drawer-create-rule').addEventListener('click', () => {
      const name = $('#nr-name').value.trim() || 'custom-rule';
      const ext = $('#nr-ext').value.trim().replace(/^\./, '') || 'txt';
      const action = $('#nr-action').value;
      const target = $('#nr-target').value.trim() || 'VS Code';
      const labelMap = {
        open: ['静默打开', 'tag-brand'],
        pin_picker: ['置顶弹窗', 'tag-success'],
        filter_picker: ['过滤弹窗', ''],
        block_warn: ['安全拦截', 'tag-warn'],
      };
      RULES.unshift({
        id: `custom-${Date.now()}`,
        name,
        enabled: true,
        profileOnly: null,
        action,
        actionLabel: labelMap[action][0],
        actionCls: labelMap[action][1],
        target,
        conds: [`ext: ${ext}`],
        matchFn: (val) => val.toLowerCase().endsWith(`.${ext.toLowerCase()}`),
        enriched: [`ext: ${ext}`, '来源: 新建用户规则'],
        actionDesc: `${action} → ${target}`,
        cmd: (val) => `${target} "${val}"`,
      });
      closeDrawer();
      $('#rule-tester-input').value = `D:\\Data\\sample.${ext}`;
      runRuleTester($('#rule-tester-input').value);
      showToast(`已新增规则 ${name} 并实时写回 config.toml`);
    });
  });

  // Rule Tester
  const testerInput = $('#rule-tester-input');
  testerInput.addEventListener('input', (e) => runRuleTester(e.target.value));
  $$('[data-test-val]').forEach((btn) => {
    btn.addEventListener('click', () => {
      testerInput.value = btn.dataset.testVal;
      runRuleTester(btn.dataset.testVal);
    });
  });

  // Incognito & Clear History
  $('#incognito-check').addEventListener('change', (e) => {
    incognitoMode = e.target.checked;
    $('#sidebar-live-dot').classList.toggle('warn', incognitoMode);
    $('#sidebar-daemon-label').textContent = incognitoMode ? '守护进程（无痕）' : '守护进程运行中';
    showToast(incognitoMode ? '已开启无痕模式：不再写入 SQLite 打开历史' : '已关闭无痕模式');
  });

  $('#btn-clear-history').addEventListener('click', () => {
    if (!HISTORY_LIST.length) return;
    clearedHistoryBackup = [...HISTORY_LIST];
    HISTORY_LIST = [];
    renderHistoryPage();
    showToast('已清空本地打开历史（可在列表区撤销）');
  });

  // One-click Restore COM
  $('#btn-restore-com').addEventListener('click', () => {
    const com = INTEGRATIONS.find((x) => x.id === 'hkcu-com');
    if (com) com.enabled = false;
    renderIntegrationPage();
    showToast('已执行 pyl repair --restore-com，HKCU 接管键已安全清除并回退原生', '4.1 ms');
  });

  // Settings Page Controls
  $$('[data-set-theme]').forEach((card) => {
    card.addEventListener('click', () => applyTheme(card.dataset.setTheme));
  });

  $$('#seg-picker-layout button').forEach((btn) => {
    btn.addEventListener('click', () => {
      syncLayoutUI(btn.dataset.val);
      showToast(`默认弹窗形态已设为：${btn.textContent}`);
    });
  });

  $('#set-quick-preview').addEventListener('change', (e) => {
    syncPreviewUI(e.target.checked);
    showToast(`默认轻量文件速览已${e.target.checked ? '开启' : '关闭'}`);
  });

  $$('#seg-window-pos button').forEach((btn) => {
    btn.addEventListener('click', () => {
      windowPos = btn.dataset.val;
      $$('#seg-window-pos button').forEach((b) => b.classList.toggle('active', b === btn));
      showToast(`弹窗定位方式已设为：${btn.textContent}`);
    });
  });

  $$('#seg-memory-mode button').forEach((btn) => {
    btn.addEventListener('click', () => {
      syncMemoryModeUI(btn.dataset.val);
      showToast(`已切换为${btn.textContent}`);
    });
  });

  $('#set-autostart').addEventListener('change', (e) => {
    autostartEnabled = e.target.checked;
    showToast(`开机静默自启已${autostartEnabled ? '开启' : '关闭'}`);
  });

  $('#btn-export-config').addEventListener('click', () => {
    showToast('已导出 Pylaios 配置包（config.toml + trusted_dirs.json）');
  });
  $('#btn-import-config').addEventListener('click', () => {
    showToast('已打开配置文件选择窗口，支持无损合并规则');
  });
  $('#btn-reset-settings').addEventListener('click', () => {
    applyTheme('white', true);
    syncLayoutUI('grid');
    syncPreviewUI(false);
    syncMemoryModeUI('fast');
    $('#set-autostart').checked = true;
    autostartEnabled = true;
    showToast('已恢复默认通用设置');
  });

  // Initial Renders
  applyTheme('white', true);
  syncMemoryModeUI('fast');
  renderPicker();
  renderConsoleApps();
  renderProfilesPage();
  renderHistoryPage();
  renderIntegrationPage();
  runRuleTester(testerInput.value);
}

init();
