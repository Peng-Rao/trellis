<img src="docs/icon.png" width="128" alt="Trellis 图标" align="right">

# Trellis

[English](README.md) | **简体中文**

[![CI](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml/badge.svg)](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Linux](https://img.shields.io/badge/Linux-x64-black?logo=linux)
![Windows](https://img.shields.io/badge/Windows-x64-black?logo=windows)
![Rust 2024](https://img.shields.io/badge/Rust-2024_edition-orange?logo=rust)

**一款轻量的文献管理工具，支持 macOS、Linux 和 Windows，基于 [GPUI](https://www.gpui.rs) 用 Rust 编写。**

Trellis 让 PDF 留在它们原本所在的位置，并自动补全元数据。论文在文献库旁边以标签页打开，并停在你上次读到的那一页。选中文字即可高亮或添加笔记；你在其他任何 PDF 阅读器里做的标注，Trellis 也能读取，并通过你自己编写的模板把论文和标注转成 Markdown 笔记。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library.png">
  <img src="docs/screenshots/library-light.png" alt="Trellis 文献库：侧边栏、带阅读进度的论文列表和检查器">
</picture>

> 截图使用的是示例数据：`trellis seed-demo` 添加的论文，以及一篇虚构的论文。

## 概览

- **文件留在原处。** Trellis 只链接你自己文件夹里的 PDF。它可以帮你把文件整理到一个文件夹里，但只在你要求时才这样做。
- **元数据自动补全。** 从 PDF、DOI、arXiv 编号或 ISBN 出发，Trellis 同时查询七个开放数据源，并合并它们的结果。
- **内置阅读器。** PDF 在标签页中打开，记住你读到的页码，并显示阅读进度。
- **高亮与笔记。** 选中文字后可以用八种颜色之一高亮，或附上一条笔记。在预览、Acrobat、Zotero 或其他阅读器里做的标注也会被读取。
- **笔记由你决定格式。** 模板把论文及其标注转成 Markdown 或 TextBundle；BibTeX、RIS 和命令行工具负责其余的事。
- **与你的 AI 助手协作。** Claude、ChatGPT/Codex、Cursor 等助手可以通过 MCP 搜索、阅读、引用和整理你的文献库，Trellis 技能会教你的智能体用好它。
- **使用你的语言。** 支持 English、简体中文、繁體中文、日本語、Deutsch、Français 和 Español，默认跟随系统语言，也可以自行选择。
- **小而快。** 原生 Rust 应用，没有网页视图，没有后台服务，整个文献库就是一个 SQLite 文件。

## 设计理念

### 1. 链接，而不是锁定

文献管理工具不应该占有你的文件。Trellis 为每个 PDF 只保存一个路径，从不复制。你可以通过 Trellis 重命名和移动文件，也可以保留你已有的文件夹结构。找不到的文件会被标记为缺失，而不是悄悄消失。

### 2. 在管理的地方阅读

阅读就在文献库旁边进行，而不是在一个对文献库一无所知的独立应用里。阅读器记住你的页码，列表显示你的进度，高亮一做出来就出现在检查器中。

### 3. 生来轻量

Trellis 专注于日常的阅读和引用，舍弃了大多数人从不使用的功能：没有账号，没有同步服务，也没有插件。

### 4. 开放格式

你的文献库是一个 SQLite 文件，放在你可以自行备份的文件夹里。笔记是由你掌控的模板生成的纯 Markdown。BibTeX 和 RIS 可以导入也可以导出，`trellis` 命令行工具可以在脚本中读取文献库。

## 功能

### 1. 三栏式文献库

- 侧边栏包含智能视图（**全部论文**、**未归档**、**缺少 DOI**、**缺少 PDF**）、最多三层嵌套的**集合**，以及带颜色的**标签**。
- 论文列表的列可排序、可调整宽度：标题、作者、年份、来源、评分、阅读进度和 IF，另有可选的备注和添加日期。列宽会自动适应窗口，不会被检查器遮住。
- **IF** 是期刊的影响力，在后台自动查询。期刊影响因子本身属于 Clarivate，需要授权，因此 Trellis 显示 [OpenAlex](https://openalex.org) 提供的开放替代指标：两年平均被引次数，即期刊在前两年发表的每篇作品于去年获得的平均引用数。数值与官方影响因子接近，但并不相同。检查器中还会显示期刊的 h 指数。
- 检查器中的每个字段都可编辑，离开字段时自动保存。
- 把论文拖到集合或标签上即可归档；拖动集合可以嵌套或调整顺序。

### 2. 多种导入方式

- 把 PDF、整个文件夹（递归查找）、`.bib` 或 `.ris` 文件拖到窗口上，或按 <kbd>⌘O</kbd>。
- 通过 DOI、arXiv 编号或 ISBN 添加论文，也可以手动填写。
- 一步从 **Zotero** 迁移：条目、集合、标签和 PDF 附件。
- 遇到文献库中已有的论文时，可以选择**跳过**或**替换**，可单次选择，也可应用于整个导入。

### 3. 自动元数据

- Trellis 读取 PDF 的文档信息，并在前几页中查找 DOI、arXiv 编号或 ISBN。
- 它同时查询 **Crossref、OpenAlex、Semantic Scholar、arXiv 和 DataCite**，ISBN 还会查询 **Open Library 和 Google Books**，并逐字段合并结果。
- 如果查到的记录标题与 PDF 自身的标题不符，就会被舍弃，这样从参考文献里抄来的 DOI 就不会被误认为是论文本身。

### 4. 标签页阅读器

![在标签页中打开的论文，带目录和两处高亮](docs/screenshots/reader.png)

- 按 <kbd>Return</kbd> 或点击论文的进度条，即可在文献库旁的标签页中打开它。可以同时打开任意多篇；文献库标签页以你当前所在的集合命名。
- PDF 会停在你上次读到的那一页。目录显示在左侧，<kbd>⌘F</kbd> 可搜索全文。
- 页面由 Google 的 [PDFium](https://pdfium.googlesource.com/pdfium/)（Chrome 使用的引擎）渲染，在各个平台上效果一致。

### 5. 高亮与笔记

<table>
  <tr>
    <td><img src="docs/screenshots/selection-menu.png" alt="选中文字后出现的菜单：高亮颜色、添加笔记和复制"></td>
    <td><img src="docs/screenshots/highlight-note.png" alt="为一处高亮撰写笔记"></td>
  </tr>
</table>

- 选中文字或双击一个单词，就会出现菜单：选一种颜色进行高亮，选**添加笔记**进行高亮并撰写笔记，或选**复制**。
- 点击一处高亮，可以更改颜色、编辑笔记或删除它。
- 高亮保存在你的文献库中，从不写入 PDF，文件本身保持原样。

### 6. 读取任何阅读器的标注

![检查器的“标注”页列出高亮及其笔记](docs/screenshots/annotations.png)

- 在任何 PDF 阅读器中做的高亮、下划线、删除线、便笺、文本框、矩形和圆形标注，都会在 PDF 变化时重新读取。
- 矩形和圆形标注会保存为图片，非常适合图表和表格。
- 检查器的**标注**页按阅读顺序列出它们，与你在 Trellis 中做的高亮放在一起。

### 7. 阅读进度

- 阅读时会自动保存当前页码，并在列表、每个标签页下方和阅读器底部显示进度。
- 按阅读进度排序，就能看到哪些论文读了一半、哪些已经读完。

### 8. 模板与导出

![模板设置：笔记模板与标注模板](docs/screenshots/templates.png)

- 两个可编辑的模板：一个用于论文，一个用于每条标注。`{{var}}` 插入一个值，`{{#var}}…{{/var}}` 仅在有值时显示，`{{^var}}…{{/var}}` 仅在为空时显示。
- 笔记导出为 Markdown；包含标注图片时导出为 TextBundle。
- BibTeX 导出支持引用键模式（`{auth}:{year}`、`{Auth}{year}`、`{auth}{title}` 等），并可选择要包含的字段。也支持 RIS 导出，任何格式都可以复制到剪贴板。

### 9. 文件由你掌控

- 可以在内置阅读器或你指定的阅读器中打开 PDF，在访达或文件管理器中显示它，或替换它。
- 也可以选择把 PDF 复制或移动到一个文件夹中（iCloud 云盘或 Dropbox 文件夹均可），按年份、集合或第一作者姓氏首字母分子文件夹，并按模板重命名。

### 10. 自动化与备份

- `trellis` 命令行工具可以搜索、查看、渲染和导出论文，并在应用中打开它们。
- `trellis://paper/<id>` 链接可以跳回某篇论文；论文选择器可以配合苹果的“快捷指令”使用。
- 把整个文献库备份为 zip 文件，并可从中恢复。

### 11. AI 助手

- `trellis mcp` 通过模型上下文协议（MCP）把文献库提供给 AI 助手。它们可以搜索、阅读 PDF 和引用；在你允许时，还可以写笔记、加标签、归类和添加新论文。它们永远无法删除任何内容。
- Trellis 技能教你的智能体依据你的文献库回答问题，使用你的引用键，并给出页码。设置 → AI 提供一条提示词，发给智能体即可完成安装。
- 设置 → AI 可以为 Claude Code、Codex、Claude Desktop、Cursor 等一键完成设置。详见 [AI 助手](#ai-助手)。

### 12. 多语言

- 整个界面（包括 PDF 阅读器）都已翻译为简体中文、繁体中文、日语、德语、法语和西班牙语。
- Trellis 默认跟随系统的首选语言。可以在 设置 → 通用 → 语言 中选择其他语言，切换立即生效，无需重启。
- 在「设置 → 通用 → 字体大小」中，用 − 和 + 在 11 到 17 之间调整界面字号，点击重置按钮可恢复默认值 13。调整立即生效，不影响 PDF 页面缩放。
- 论文、笔记和导出内容保持你写下的原样；帮助页面为英文。

### 13. 在多台 Mac 之间同步

- 打开 设置 → 同步，开启同步的每台 Mac 上的文献库都会保持一致：论文、笔记、标签、分类、高亮和阅读位置都通过 iCloud 云盘同步，除了 iCloud 不需要任何账户或服务器。
- PDF 会复制到同步文件夹，在一台 Mac 上添加的论文，在其他 Mac 上也能打开。存放在其他位置的 PDF 保持原位不动。
- 同一篇论文在两台 Mac 上都被修改时，以较晚的修改为准。也可以不用 iCloud 云盘，改用任何由同步服务镜像的文件夹（Dropbox、Syncthing、网络共享）。

## 典型工作流

### 从 PDF 到笔记

1. 把 PDF 拖到窗口上。Trellis 找到它的 DOI，并补全标题、作者、期刊和摘要。
2. 按 <kbd>Return</kbd> 在标签页中阅读，边读边高亮重点、添加笔记。
3. 按 <kbd>⇧⌘C</kbd> 把论文复制为 Markdown（如果在设置中勾选了包含标注，则连同标注一起），或按 <kbd>⌘E</kbd> 把笔记文件导出到你的笔记文件夹。

### 从 DOI 到引用

1. 按 <kbd>⇧⌘D</kbd>，粘贴 DOI、arXiv 编号或 ISBN。
2. 把新论文拖到某个集合中归档。
3. 按 <kbd>⌥⌘C</kbd> 复制它的 BibTeX，或为 LaTeX 导出整个集合的 `.bib` 文件。

### 接着上次读

1. 按**阅读进度**对列表排序。
2. 点击一篇读了一半的论文的进度条，它会停在你上次读到的那一页。

## 开始使用

### 下载

从 [Releases 页面](https://github.com/Peng-Rao/trellis/releases/latest) 获取最新版本：

| 平台 | 安装程序 | 压缩包 |
| --- | --- | --- |
| macOS 14+（Apple 芯片） | `Trellis-<版本>-macos-arm64.dmg`：打开后把 Trellis 拖到“应用程序” | `Trellis-<版本>-macos-arm64.zip` |
| Linux x64（Debian、Ubuntu） | `trellis_<版本>_amd64.deb`：`sudo apt install ./trellis_<版本>_amd64.deb` | `Trellis-<版本>-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-<版本>-windows-x64-setup.exe` | `Trellis-<版本>-windows-x64.zip` |

`.deb` 会安装到 `/opt/trellis`，把 Trellis 加入应用程序菜单，并把 `trellis` 加入 PATH。Windows 安装程序会把 Trellis 加入开始菜单，可在**设置 → 应用**中卸载。使用压缩包时，请把文件放在一起再运行 `TrellisApp`：它会从自己所在的文件夹加载 PDFium。

这些构建暂未签名。在 macOS 上，首次打开时请右键点按 Trellis 并选择**打开**；在 Windows 上，请在 SmartScreen 中选择**更多信息 → 仍要运行**。`main` 分支上的每次 CI 运行也会把同样的安装包作为[构建产物](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)上传。

### 从源码构建

需要 **Rust 1.88** 或更高版本。在 Linux 上，请先安装 GPUI 所需的系统库（以下为 Debian 和 Ubuntu 的包名）：

```sh
sudo apt-get install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libvulkan1
```

然后在任意平台上（Windows 上请使用 Git Bash）：

```sh
git clone https://github.com/Peng-Rao/trellis.git
cd trellis
script/package.sh         # 为当前系统进行发布构建，输出到 dist/
```

`script/package.sh` 会为你的平台下载固定版本的 PDFium（通过 `script/fetch-pdfium.sh`，并校验校验和），以发布模式构建，并把当前平台的安装程序和压缩包输出到 `dist/`（Windows 安装程序需要 [Inno Setup](https://jrsoftware.org/isinfo.php)）。在 macOS 上，`script/bundle.sh` 只构建 `dist/Trellis.app`（加上 `--debug` 构建更快）。

开发时，只要运行过一次 `script/fetch-pdfium.sh`，就可以在任意平台上用 `cargo run -p trellis-app` 启动。

### 文献库的位置

| 平台 | 文献库文件夹 |
| --- | --- |
| macOS | `~/Library/Application Support/Trellis` |
| Linux | `~/.local/share/Trellis`（或 `$XDG_DATA_HOME/Trellis`） |
| Windows | `%APPDATA%\Trellis` |

如果想在不影响它的情况下试用，可以把 `TRELLIS_DATA_DIR` 指向另一个文件夹，并填入示例论文：

```sh
export TRELLIS_DATA_DIR=/tmp/trellis-dev
cargo run -p trellis-cli -- seed-demo
cargo run -p trellis-app
```

## 键盘快捷键

在 Linux 和 Windows 上，macOS 中使用 <kbd>⌘</kbd> 的地方请改用 <kbd>Ctrl</kbd>。

| 按键 | 操作 |
| --- | --- |
| <kbd>Return</kbd> | 在标签页中打开 PDF |
| <kbd>Space</kbd> | 快速查看（在 Linux 和 Windows 上为在标签页中打开） |
| <kbd>Delete</kbd> | 删除选中的论文 |
| <kbd>⌘F</kbd> | 搜索文献库，或在标签页中搜索 PDF |
| <kbd>⌘O</kbd> | 导入文件 |
| <kbd>⇧⌘D</kbd> | 通过 DOI、arXiv 编号或 ISBN 添加 |
| <kbd>⌘N</kbd> | 手动添加 |
| <kbd>⌘R</kbd> | 刷新元数据 |
| <kbd>⇧⌘C</kbd> | 复制为 Markdown |
| <kbd>⌥⌘C</kbd> | 复制 BibTeX |
| <kbd>⌘E</kbd> | 导出笔记 |
| <kbd>⌥⌘S</kbd> / <kbd>⌥⌘I</kbd> | 显示或隐藏侧边栏 / 检查器 |
| <kbd>⌘W</kbd> | 关闭 PDF 标签页 |
| <kbd>⌃Tab</kbd> / <kbd>⌃⇧Tab</kbd> | 下一个 / 上一个标签页 |
| <kbd>⌘1</kbd> | 回到文献库 |
| <kbd>⌘,</kbd> | 设置 |

## 命令行

`trellis` 工具与应用放在一起：在 macOS 上位于应用包内的 `Trellis.app/Contents/MacOS/trellis`，在 Linux 和 Windows 上与 `TrellisApp` 位于同一文件夹。它读取文献库时不会锁住应用，因此可以在应用运行时放心使用。只有 `trellis mcp` 会在助手请求时写入（见 [AI 助手](#ai-助手)）。

```sh
trellis search attention                    # 引用键、年份、作者、标题
trellis show vaswani:2017 --json
trellis render vaswani:2017 --annotations   # 用你的模板生成 Markdown
trellis copy vaswani:2017                   # 渲染后复制到剪贴板
trellis bibtex > library.bib                # 整个文献库，或指定引用键
trellis export --dir ~/Notes vaswani:2017
trellis open vaswani:2017                   # 在 Trellis 中显示
trellis pick --annotations                  # 在窗口中选择一篇论文并输出
trellis mcp                                 # 为 AI 助手提供文献库服务
```

`trellis copy` 在 macOS 上使用 `pbcopy`，在 Windows 上使用 `clip`，在 Linux 上使用 `wl-copy` 或 `xclip`。在 macOS 的**快捷指令**中，添加一个运行 `trellis pick --annotations` 的“运行 Shell 脚本”操作，再把输出发送到 Obsidian、Bear、Notion 或剪贴板。模板变量 `trellisurl` 会链接回 Trellis 中的这篇论文。

## AI 助手

Trellis 可以与 Claude、ChatGPT/Codex、Cursor 以及任何支持[模型上下文协议（MCP）](https://modelcontextprotocol.io)的助手配合使用。`trellis` 工具通过 `trellis mcp` 提供文献库服务。它读取与应用相同的 SQLite 文件，因此应用无需运行；助手做出的修改，应用会在几秒内显示出来。

**在应用中设置。** 打开 **设置 → AI**，那里会列出适用于这台电脑的确切命令或配置，每一项都有复制按钮：

```sh
claude mcp add --scope user trellis -- /Applications/Trellis.app/Contents/MacOS/trellis mcp   # Claude Code
codex mcp add trellis -- /Applications/Trellis.app/Contents/MacOS/trellis mcp                 # Codex
```

对于 Claude Desktop、Cursor 和大多数其他应用，把下面的内容加入它们的 MCP 配置（在 Claude Desktop 中：设置 → 开发者 → 编辑配置）：

```json
{
  "mcpServers": {
    "trellis": {
      "command": "/Applications/Trellis.app/Contents/MacOS/trellis",
      "args": ["mcp"]
    }
  }
}
```

在 Linux 上命令是 `/usr/bin/trellis`；在 Windows 上是 `C:\Program Files\Trellis\trellis.exe`。

**工具。** 助手可以使用这些工具：

| 工具 | 作用 |
| --- | --- |
| `search_papers` | 按关键词、分类和标签搜索 |
| `get_paper` | 元数据、摘要、笔记、标签、分类、阅读进度、高亮和标注 |
| `read_paper` | PDF 的文本，每次读取几页 |
| `list_collections`、`list_tags` | 文献库的组织方式 |
| `export_citations` | BibTeX、RIS，或用你的笔记模板生成的 Markdown |
| `set_note` | 追加（或替换）论文笔记 |
| `tag_papers`、`add_to_collection` | 为论文加标签、归入分类 |
| `add_paper` | 通过 DOI、arXiv 编号或 ISBN 添加论文 |

任何内容都不会被删除。如果只想让助手读取，可以在 设置 → AI 中关闭 **Let assistants change the library**（允许助手修改文献库），或者用 `trellis mcp --read-only` 启动服务。

**Trellis 技能（Skill）。** 一个[技能](skills/trellis/SKILL.md)会教你的智能体如何使用你的文献库：先搜索再回答，使用你的引用键且绝不编造文献，为观点标注页码，并撰写文献综述和阅读笔记。在 设置 → AI 中点击 **Copy Prompt**（复制提示词），会复制一条包含该技能的消息。把它发给 Claude Code、Codex 或其他智能体，智能体就会把技能保存到它存放技能的位置。

## 配置

| 变量 | 用途 |
| --- | --- |
| `TRELLIS_DATA_DIR` | 文献库文件夹，默认为上文所列的平台文件夹 |
| `TRELLIS_APP` | `trellis pick` 和 `trellis open` 启动的应用程序路径 |
| `TRELLIS_PDFIUM` | PDFium 库文件或其所在文件夹（当它不在应用旁边时） |
| `TRELLIS_LOG` | 应用的日志过滤规则，例如 `debug` |

其他所有偏好设置都在设置窗口中，保存在文献库文件夹的 `settings.toml` 里。

## 架构

```
crates/core   trellis-core   数据模型、SQLite 存储、搜索/排序、BibTeX 与 RIS、元数据服务、
                             模板、导出、文件整理、Zotero 导入、备份（不依赖 GPUI）
crates/pdf    trellis-pdf    文本、标注、区域渲染均通过 PDFium；macOS 上另有快速查看
crates/pdfium trellis-pdfium 每个进程只加载一次 PDFium，并串行化对它的调用
crates/cli    trellis-cli    `trellis` 命令行工具和 MCP 服务器（`trellis mcp`）
app           trellis-app    GPUI 应用（使用 gpui-component 组件）
vendor/gpui-pdf              标签页中的 PDF 阅读器：修改为使用 PDFium 渲染的 gpui-pdf
skills/trellis               Trellis 技能（应用会把它放进提供给你的提示词中）
```

- `gpui-kit` 和 `gpui-component` 固定在确切版本，因为 GPUI 尚未到 1.0，小版本之间也会有变化。
- 网络和 PDF 相关工作都在 `blocking` 线程池中运行，从不占用 GPUI 的执行器。
- PDFium 在运行时加载：macOS 上从 `Trellis.app/Contents/Frameworks` 加载，Linux 和 Windows 上从 `TrellisApp` 所在文件夹加载。`script/fetch-pdfium.sh` 会把适用于你平台的固定版本下载到 `vendor/pdfium`；打包脚本会自动运行它，开发构建也从那里加载。
- 每次修改都先写入 SQLite，然后从数据库重建内存中的文献库。
- `trellis-core`、`trellis-cli`、`trellis-pdfium` 和修改过的阅读器禁止使用 `unsafe`；其余代码也拒绝 `unsafe`，只有三个模块例外，因为它们调用的 API 没有安全绑定：`app/src/memory.rs`（把释放的内存还给系统）、`crates/pdf/src/annot_colors.rs`（通过 PDFium 的 C API 读取标注颜色）和 `crates/pdf/src/quicklook.rs`（快速查看）。其中每个 unsafe 块都带有 `SAFETY:` 注释，并由 clippy 检查。
- 应用的可执行文件名为 `TrellisApp` 而不是 `Trellis`：macOS 文件系统不区分大小写，`Trellis` 和命令行工具 `trellis` 无法放在同一个文件夹中。

## 开发

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
script/fetch-pdfium.sh                          # 只需一次：PDF 测试需要 PDFium
cargo test --workspace                          # 单元测试，无需联网
cargo test -p trellis-core -- --ignored         # 在线元数据查询测试
script/icon.sh                                  # 从 assets/icon.svg 重新生成 AppIcon.icns
```

### 翻译

界面中的每个字符串都用英文编写，并包在 `t!("…")` 中；含有变量时使用 `tf!("… {n} …", n = …)`。英文原文就是 `app/locales/<code>.toml` 中的键。如果某种语言缺少代码用到的字符串、保留了不再使用的字符串，或丢掉了 `{占位符}`，`cargo test -p trellis-app` 就会失败。要新增一种语言，请添加对应文件，并在 `app/src/i18n.rs` 的 `LANGUAGES` 中加入一项。

每次推送和拉取请求时，CI 都会在 macOS、Linux 和 Windows 上运行 Clippy、测试并生成发布包（格式检查只在 Linux 上运行），并把各平台的安装包作为构建产物上传。

## 致谢

Trellis 是受 [Lattice](https://github.com/stringer07/Lattice_release) 启发的独立实现。Lattice 是一款用 Swift 编写的原生 macOS 文献管理工具。Trellis 的功能和三栏式设计参考了 Lattice，但没有共用任何代码。
