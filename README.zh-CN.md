<img src="docs/icon.png" width="128" alt="Trellis 图标" align="right">

# Trellis

[English](README.md) | **简体中文**

[![CI](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml/badge.svg)](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)
![Linux](https://img.shields.io/badge/Linux-x64-black?logo=linux)
![Windows](https://img.shields.io/badge/Windows-x64-black?logo=windows)
![Rust 2024](https://img.shields.io/badge/Rust-2024_edition-orange?logo=rust)

**一款轻量的文献管理工具，支持 macOS、Linux 和 Windows，基于 [Rune](https://github.com/anomalyco/rune) 用 Rust 编写。**

Trellis 在自己的文件夹中为你的 PDF 保存一份副本，并自动补全元数据。论文在文献库旁边以标签页打开，并停在你上次读到的那一页。选中文字即可高亮或添加笔记；你在其他任何 PDF 阅读器里做的标注，Trellis 也能读取，并通过你自己编写的模板把论文和标注转成 Markdown 笔记。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/library.png">
  <img src="docs/screenshots/library-light.png" alt="Trellis 文献库：侧边栏、带阅读进度的论文列表和检查器">
</picture>

> 截图使用的是示例数据：`trellis seed-demo` 添加的论文，以及一篇虚构的论文。

## 概览

- **PDF 集中保存。** 你添加的每个 PDF 都会复制到 Trellis 自己的文件夹，即使你清理了下载文件夹，论文的 PDF 也还在。你添加的原文件不会被移动、修改或删除。
- **元数据自动补全。** 从 PDF、DOI、arXiv 编号或 ISBN 出发，Trellis 同时查询七个开放数据源，并合并它们的结果。
- **内置阅读器。** PDF 在标签页中打开，记住你读到的页码，并显示阅读进度。
- **高亮与笔记。** 选中文字后可以用八种颜色之一高亮，或附上一条笔记。在预览、Acrobat、Zotero 或其他阅读器里做的标注也会被读取。
- **笔记由你决定格式。** 模板把论文及其标注转成 Markdown 或 TextBundle；BibTeX、RIS 和命令行工具负责其余的事。
- **就论文提问。** 文献库和阅读器旁的助手会根据你添加到对话中的 PDF 和网页回答问题，并在你要求时为 PDF 添加高亮和目录，使用你的 OpenCode Go 订阅。
- **与你的 AI 智能体协作。** Trellis 技能教 Claude Code、Codex 等智能体通过 `trellis` 命令行工具搜索、阅读、高亮、引用和整理你的文献库。
- **使用你的语言。** 支持 English、简体中文、繁體中文、日本語、Deutsch、Français 和 Español，默认跟随系统语言，也可以自行选择。
- **小而快。** 原生 Rust 应用，没有网页视图，没有后台服务，整个文献库就是一个 SQLite 文件。

## 设计理念

### 1. 妥善保存，而不是锁定

论文的 PDF 不应该因为你整理了某个文件夹就消失。Trellis 为每个 PDF 保存自己的副本：文件名清晰可读的普通 PDF，放在你可以浏览、搜索和备份的普通文件夹里。你的原文件保持原样。无法复制的 PDF 会连同原因一起列出，对应的论文仍指向原文件。

### 2. 在管理的地方阅读

阅读就在文献库旁边进行，而不是在一个对文献库一无所知的独立应用里。阅读器记住你的页码，列表显示你的进度，高亮一做出来就出现在检查器中。

### 3. 生来轻量

Trellis 专注于日常的阅读和引用，舍弃了大多数人从不使用的功能：没有账号，没有同步服务，也没有插件。

### 4. 开放格式

你的文献库是一个 SQLite 文件和一个 PDF 文件夹，一起放在你可以自行备份的文件夹里。笔记是由你掌控的模板生成的纯 Markdown。BibTeX 和 RIS 可以导入也可以导出，`trellis` 命令行工具可以在脚本中读取文献库。

## 功能

### 1. 三栏式文献库

- 侧边栏包含智能视图（**全部论文**、**未归档**、**缺少 DOI**、**缺少 PDF**）、最多三层嵌套的**集合**，以及带颜色的**标签**。
- 论文列表的列可排序、可调整宽度：标题、作者、年份、来源、评分、进度和 IF，另有可选的备注和添加日期。列宽会自动适应窗口，不会被检查器遮住。
- 重新打开 Trellis 时，会回到上次选中的集合、标签或智能视图。
- **IF** 是期刊的影响力，在后台自动查询。期刊影响因子本身属于 Clarivate，需要授权，因此 Trellis 显示 [OpenAlex](https://openalex.org) 提供的开放替代指标：两年平均被引次数，即期刊在前两年发表的每篇作品于去年获得的平均引用数。数值与官方影响因子接近，但并不相同。检查器中还会显示期刊的 h 指数。
- 检查器中的每个字段都可编辑，离开字段时自动保存。检查器顶部显示 PDF 第一页的预览，点击即可阅读论文；还会显示论文的添加日期和修改日期。
- 把论文拖到集合或标签上即可归档；从当前所在的集合拖到另一个集合会移动论文，按住 <kbd>⌥</kbd> 则同时保留在两个集合中。拖动集合可以嵌套或调整顺序。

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

![在标签页中打开的论文，带目录、两处高亮和笔记面板](docs/screenshots/reader.png)

- 按 <kbd>Return</kbd> 或点击论文的进度，即可在文献库旁的标签页中打开它。可以同时打开任意多篇；点击**文献库**标签页即可返回。
- PDF 会停在你上次读到的那一页。目录显示在左侧，<kbd>⌘F</kbd> 可搜索全文。
- 在 Mac 上，页面由 macOS 自身（CoreGraphics，经由 Rune）绘制；在 Linux 和 Windows 上由用 Rust 编写的 PDF 渲染器 [hayro](https://github.com/LaurenzV/hayro) 绘制。应用无需附带额外的库。

### 5. 高亮与笔记

<table>
  <tr>
    <td><img src="docs/screenshots/selection-menu.png" alt="选中文字后，文字上方浮现高亮颜色、添加笔记和复制"></td>
    <td><img src="docs/screenshots/highlight-note.png" alt="为一处高亮撰写笔记"></td>
  </tr>
</table>

- 选中文字或双击一个单词，文字上方会浮现一个工具条，提供八种高亮颜色、**添加笔记**（高亮并撰写笔记）和**复制**。
- 指针移到高亮上时它会变亮；点击它可以更改颜色、编辑笔记或删除它。
- 页面旁的**笔记**面板按阅读顺序列出你的高亮和笔记。点击一条即可跳到它，点击铅笔可以编辑。论文有高亮时面板会自动打开；工具栏上的笔记按钮可以显示或隐藏它。
- 助手或你自己的智能体可以替你高亮段落、添加笔记和制作目录；它制作的目录会取代 PDF 自带的目录显示，直到你移除它。详见 [AI 助手](#ai-助手)。
- 这些内容都保存在你的文献库中，从不写入 PDF，文件本身保持原样。

### 6. 读取任何阅读器的标注

![检查器的“标注”页列出高亮及其笔记](docs/screenshots/annotations.png)

- 在任何 PDF 阅读器中做的高亮、下划线、删除线、便笺、文本框、矩形和圆形标注，都会在 PDF 变化时重新读取。
- 矩形和圆形标注会保存为图片，非常适合图表和表格。
- 检查器的**标注**页按阅读顺序列出它们，与你在 Trellis 中做的高亮放在一起。

### 7. 阅读进度

- 阅读时会自动保存当前页码，在列表和阅读器工具栏中显示进度，再次打开 PDF 时会回到这一页。
- 按进度排序，就能看到哪些论文读了一半、哪些已经读完。

### 8. 模板与导出

![模板设置：笔记模板与标注模板](docs/screenshots/templates.png)

- 两个可编辑的模板：一个用于论文，一个用于每条标注。`{{var}}` 插入一个值，`{{#var}}…{{/var}}` 仅在有值时显示，`{{^var}}…{{/var}}` 仅在为空时显示。
- 笔记导出为 Markdown；包含标注图片时导出为 TextBundle。
- BibTeX 导出支持引用键模式（`{auth}:{year}`、`{Auth}{year}`、`{auth}{title}` 等），并可选择要包含的字段。也支持 RIS 导出，任何格式都可以复制到剪贴板。

### 9. 文件由你掌控

- 可以在内置阅读器或你指定的阅读器中打开 PDF，在访达或文件管理器中显示它，或替换它。
- 每个 PDF 都会复制到 Trellis 文献库文件夹中的 `PDFs` 文件夹，并可按年份、集合或第一作者姓氏首字母分子文件夹。副本可以在添加时或之后按模板命名。详见[文献库的位置](#文献库的位置)。

### 10. 自动化与备份

- `trellis` 命令行工具可以搜索、查看、阅读、渲染和导出论文，导入论文、加标签、归类、写笔记，为 PDF 添加高亮和目录，并在应用中打开它们。
- `trellis://paper/<id>` 链接可以跳回某篇论文；论文选择器可以配合苹果的“快捷指令”使用。
- 把文献库的数据库和设置备份为 zip 文件，并可从中恢复。备份不包含 PDF，如需保留，请另外复制 `PDFs` 文件夹。

### 11. AI 助手

- 助手面板（右上角的按钮，或 ⌥⌘A）根据 PDF 文本回答有关对话中论文的问题，并给出页码。你可以把图片粘贴到问题中，回答里的公式会以数学排版显示。它可以搜索网页，也可以在你要求时高亮段落或制作目录。它使用你的 OpenCode Go 订阅，对话会保留下来。详见[助手面板](#助手面板)。
- Trellis 技能教你的智能体依据你的文献库回答问题，使用你的引用键，并给出页码。智能体通过 `trellis` 命令行工具工作：可以搜索、阅读 PDF 并添加高亮和目录、引用、写笔记、加标签、归类和添加新论文，但永远无法删除任何内容。
- 设置 → AI 可以一键为 Claude Code 和 Codex 安装技能，并为其他智能体提供一条提示词，发给它即可完成安装。详见 [AI 助手](#ai-助手)。

### 12. 多语言

- 整个界面（包括 PDF 阅读器）都已翻译为简体中文、繁体中文、日语、德语、法语和西班牙语。
- Trellis 默认跟随系统的首选语言。可以在 设置 → 通用 → 语言 中选择其他语言，切换立即生效，无需重启。
- 在「设置 → 通用 → 字体大小」中，用 − 和 + 在 11 到 17 之间调整界面字号，点击重置按钮可恢复默认值 13。调整立即生效，不影响 PDF 页面缩放。
- 论文、笔记和导出内容保持你写下的原样；帮助页面为英文。

### 13. 在多台 Mac 之间同步

- 打开 设置 → 同步，开启同步的每台 Mac 上的文献库都会保持一致：论文、笔记、标签、分类、高亮、在 Trellis 中制作的目录和阅读位置都通过 iCloud 云盘同步，除了 iCloud 不需要任何账户或服务器。
- 修改会在几秒内自动同步。点击窗口右上角的按钮可以立即同步。
- PDF 也会同步，在一台 Mac 上添加的论文，在其他 Mac 上也能打开。每台 Mac 都保存自己的副本，打开时无需等待 iCloud。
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

1. 按**进度**对列表排序。
2. 点击一篇读了一半的论文的进度，它会停在你上次读到的那一页。

## 开始使用

### 下载

从 [Releases 页面](https://github.com/Peng-Rao/trellis/releases/latest) 获取最新版本：

| 平台 | 安装程序 | 压缩包 |
| --- | --- | --- |
| macOS 14+（Apple 芯片） | `Trellis-<版本>-macos-arm64.dmg`：打开后把 Trellis 拖到“应用程序” | `Trellis-<版本>-macos-arm64.zip` |
| Linux x64（Debian、Ubuntu） | `trellis_<版本>_amd64.deb`：`sudo apt install ./trellis_<版本>_amd64.deb` | `Trellis-<版本>-linux-x64.tar.gz` |
| Windows 10/11 x64 | `Trellis-<版本>-windows-x64-setup.exe` | `Trellis-<版本>-windows-x64.zip` |

`.deb` 会安装到 `/opt/trellis`，把 Trellis 加入应用程序菜单，并把 `trellis` 加入 PATH。Windows 安装程序会把 Trellis 加入开始菜单，可在**设置 → 应用**中卸载。使用压缩包时，请把 `TrellisApp` 和 `trellis` 放在一起。

这些构建暂未签名。在 macOS 上，首次打开时请右键点按 Trellis 并选择**打开**；在 Windows 上，请在 SmartScreen 中选择**更多信息 → 仍要运行**。`main` 分支上的每次 CI 运行也会把同样的安装包作为[构建产物](https://github.com/Peng-Rao/trellis/actions/workflows/ci.yml)上传。

### 从源码构建

需要 **Rust 1.100** 或更高版本。在 Linux 上，请先安装 Rune 所需的系统库（以下为 Debian 和 Ubuntu 的包名）：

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

`script/package.sh` 会以发布模式构建，并把当前平台的安装程序和压缩包输出到 `dist/`（Windows 安装程序需要 [Inno Setup](https://jrsoftware.org/isinfo.php)）。在 macOS 上，`script/bundle.sh` 只构建 `dist/Trellis.app`（加上 `--debug` 构建更快）。

开发时，可以在任意平台上用 `cargo run -p trellis-app` 启动。

### 文献库的位置

| 平台 | 文献库文件夹 |
| --- | --- |
| macOS | `~/Library/Application Support/Trellis` |
| Linux | `~/.local/share/Trellis`（或 `$XDG_DATA_HOME/Trellis`） |
| Windows | `%APPDATA%\Trellis` |

其中包含数据库、设置，以及存放每个 PDF 副本的 `PDFs` 文件夹。如果旧版本的文献库引用了其他位置的 PDF，打开文献库时会把它们复制进来，原文件保持不变。在 Mac 上，与原文件位于同一磁盘的副本几乎不占用额外空间。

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
| <kbd>Delete</kbd> | 删除选中的论文 |
| <kbd>⌘Z</kbd> / <kbd>⇧⌘Z</kbd> | 撤销 / 重做对文献库的修改 |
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

`trellis` 工具与应用放在一起：在 macOS 上位于应用包内的 `Trellis.app/Contents/MacOS/trellis`，在 Linux 和 Windows 上与 `TrellisApp` 位于同一文件夹。它读取文献库时不会锁住应用，因此可以在应用运行时放心使用。只有 `import`、`note`、`tag`、`file`、`highlight` 和 `outline --set` 会写入，且任何命令都不会删除内容；打开的应用会在几秒内显示这些修改。

```sh
trellis search attention                    # 引用键、年份、作者、标题
trellis search --collection Thesis --tag to-read
trellis show vaswani:2017 --json            # 含摘要、笔记和高亮
trellis read vaswani:2017 --from 3          # PDF 的文字，每次 10 页
trellis render vaswani:2017 --annotations   # 用你的模板生成 Markdown
trellis copy vaswani:2017                   # 渲染后复制到剪贴板
trellis bibtex > library.bib                # 整个文献库，或指定引用键
trellis export --dir ~/Notes vaswani:2017
trellis import ~/Downloads/paper.pdf refs.bib 10.1038/nature14539 \
    --collection "Thesis/Background" --tag to-read
trellis note vaswani:2017 "Read for the related work."   # 追加到笔记
trellis tag vaswani:2017 devlin:2018 --add transformers
trellis file vaswani:2017 --collection "Thesis/Background"
trellis highlight vaswani:2017 --page 2 --color green --note "Key claim" \
    "the words as they are in the PDF"
trellis outline vaswani:2017                # PDF 的目录
trellis outline vaswani:2017 --set < outline.json        # 换一份目录
trellis collections                         # 以及 trellis tags
trellis open vaswani:2017                   # 在 Trellis 中显示
trellis pick --annotations                  # 在窗口中选择一篇论文并输出
```

`trellis import` 接受 PDF、包含 PDF 的文件夹、.bib 和 .ris 文件，以及 DOI、arXiv 编号或 ISBN，并像应用中的“导入”一样添加：在线查找 PDF 的元数据（`--offline` 跳过）并读取其中的批注，已在文献库中的论文会被跳过（`--replace` 则更新它们），PDF 会复制到文献库文件夹，并按设置分子文件夹和重命名。每篇论文输出一行，加 `--json` 则输出 JSON。

`trellis highlight` 在 PDF 的文字中查找这段话（不受换行和连字符影响），并用黄色或 `--color` 指定的颜色高亮。`trellis outline --set` 接受 JSON 列表，例如 `[{"title": "1 Introduction", "page": 1, "level": 1}]`，其中页码从 1 开始，第 2 级位于第 1 级之下。两者的结果都保存在你的文献库中，不会改动 PDF。

`trellis copy` 在 macOS 上使用 `pbcopy`，在 Windows 上使用 `clip`，在 Linux 上使用 `wl-copy` 或 `xclip`。在 macOS 的**快捷指令**中，添加一个运行 `trellis pick --annotations` 的“运行 Shell 脚本”操作，再把输出发送到 Obsidian、Bear、Notion 或剪贴板。模板变量 `trellisurl` 会链接回 Trellis 中的这篇论文。

## AI 助手

### 助手面板

窗口右侧的面板用你的 [OpenCode Go](https://opencode.ai/go) 订阅中的模型回答有关论文的问题。它通过你电脑上的 `opencode` 命令行工具工作，因此无需在 Trellis 中粘贴密钥：

1. 安装 [OpenCode](https://opencode.ai)，并用 `opencode auth login` 登录。
2. 点击右上角的按钮（⌥⌘A）打开面板。**设置 → AI** 会显示是否已连接；如果 Trellis 没有找到该工具，可以在那里选择它的位置。
3. 用面板中的建议或回形针添加论文，或从表格中拖入，也可以在论文的菜单中选择**询问助手**，然后提问。
4. 点击回答中提到的页码、表、图、章节或公式（例如“表 1”或“第 4 页”），即可打开 PDF 并跳到该处。
5. 也可以让它做修改：“用绿色高亮主要论点”“为局限性加上笔记”“制作目录”。回答会说明添加了什么、哪些内容没有找到，按 <kbd>⌘Z</kbd> 即可撤销。

可以把图片粘贴到问题中，例如图表的截图、复制的图片或图片文件，以询问 PDF 文本中没有的内容。一个问题最多可附 10 张图片。GLM-5.3 和 DeepSeek V4 Pro 看不到图片，其他模型都可以。回答中的公式会以数学排版显示，点击**复制**可得到其 LaTeX 代码。

问题下方的地球按钮允许模型搜索网页，默认开启，可以随时关闭。在你要求时，或论文中没有答案时，它会上网查找，并附上所用网页的链接。

论文的详细信息和 PDF 文本会随你的下一个问题一起发送；没有文本的扫描版 PDF 只发送详细信息。很长的论文可能会省略最后的页面，Trellis 会告诉你。对话保存在你的文献库中，不会同步；每个对话都是 OpenCode 中的一个会话，删除对话也会删除该会话。

你的问题、其中的图片和论文文本会发送给 OpenCode 以及所选模型的提供商。Trellis 不会列出标为 contributor 的模型，因为其提供商会用收到的内容进行训练。搜索网页时，模型的搜索内容会发送给 OpenCode 使用的搜索服务；如果你没有在 OpenCode 中选择，则由 OpenCode 选定。

网页搜索是模型唯一的工具：它不能读取文件、运行命令或打开网址。高亮和目录写在它的回答里，Trellis 会先与对话中论文的文本核对，再添加到你的文献库。模型不能更改或删除你已有的高亮。

### 你自己的智能体

能运行命令的 Claude Code、Codex 等 AI 智能体通过 Trellis [技能](skills/trellis/SKILL.md)使用你的文献库。技能教智能体使用上面的 `trellis` 命令以及如何用好它们：先搜索再回答，使用你的引用键、绝不编造文献，为论断给出页码，撰写文献综述和阅读笔记。该工具读取与应用相同的 SQLite 文件，因此应用无需运行；智能体做出的修改，应用会在几秒内显示出来。

**在应用中设置。** 打开 **设置 → AI**：

- 点击 Claude Code 或 Codex 旁的**安装技能**，会把技能保存到 `~/.claude/skills/trellis/SKILL.md` 或 `~/.codex/skills/trellis/SKILL.md`，并填好这台电脑上 `trellis` 工具的路径。更新 Trellis 后再点一次即可更新技能。
- 对于其他智能体，**复制提示词**会复制一条内含技能的消息。把它发给智能体，它会把技能保存到存放技能的位置。

智能体可以搜索、阅读 PDF 并添加高亮和目录、引用，写论文笔记、加标签和归类，以及通过 DOI、arXiv 编号或 ISBN 添加论文。它运行的任何命令都无法删除内容。

## 配置

| 变量 | 用途 |
| --- | --- |
| `TRELLIS_DATA_DIR` | 文献库文件夹，默认为上文所列的平台文件夹 |
| `TRELLIS_APP` | `trellis pick` 和 `trellis open` 启动的应用程序路径 |
| `TRELLIS_LOG` | 应用的日志过滤规则，例如 `debug` |

其他所有偏好设置都在设置窗口中，保存在文献库文件夹的 `settings.toml` 里。

## 架构

```
crates/core   trellis-core   数据模型、SQLite 存储、搜索/排序、BibTeX 与 RIS、元数据服务、
                             模板、导出、PDF 存储、Zotero 导入、备份、助手的对话及其与
                             `opencode` 的连接（不依赖界面）
crates/pdf    trellis-pdf    PDF 元数据、页面文本、标注和区域图像
crates/pdfdoc trellis-pdfdoc 用 hayro 打开、读取和渲染 PDF，供 trellis-pdf 和阅读器使用
crates/cli    trellis-cli    `trellis` 命令行工具，技能让智能体运行它
crates/reader trellis-reader 标签页中的 PDF 阅读器，基于 Rune
app           trellis-app    Rune 应用（使用 rune-kit 组件）
skills/trellis               Trellis 技能（应用会把它放进提供给你的提示词中）
```

- 界面基于 GPU 渲染的 Rust 界面框架 [Rune](https://github.com/anomalyco/rune) 及其 rune-kit 组件构建。Rune 尚未正式发布，因此固定在一个 git 修订版本。
- 网络和 PDF 相关工作都在 Rune 的任务池中运行，不会阻塞界面。
- PDF 由 hayro 以纯 Rust 读取（hayro 尚未到 1.0，因此固定到确切版本）。阅读器在 macOS 上用 CoreGraphics、在其他平台上用 hayro 绘制页面，只保留视图附近的页面，并在每页上覆盖由 hayro 生成的可选中文本层。
- Trellis 采用 MIT 许可证，见 [`LICENSE`](LICENSE)，每个发布包都附带这个文件。
- 可执行文件中内置了一些第三方内容：字体、图标、hayro 和 Rune 附带的数据，以及约 160 个 Rust crate。它们的许可证收录在 [`assets/THIRD_PARTY_NOTICES.txt`](assets/THIRD_PARTY_NOTICES.txt) 中，每个发布包都附带这个文件。`Cargo.lock` 变动后，请运行 [`script/notices.py`](script/notices.py) 更新其中的 crate 列表。列表之前的各节由人工维护：更新 Rune、hayro 或图标时，请检查它们是否需要修改。
- 每次修改都先写入 SQLite，然后从数据库重建内存中的文献库。
- Trellis 自有的 Rust 代码全部使用 Safe Rust。工作区中的每个 crate 和应用构建脚本都启用了 `#![forbid(unsafe_code)]`。第三方依赖可能使用 `unsafe`。
- 应用的可执行文件名为 `TrellisApp` 而不是 `Trellis`：macOS 文件系统不区分大小写，`Trellis` 和命令行工具 `trellis` 无法放在同一个文件夹中。

## 开发

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                          # 单元测试，无需联网
cargo test -p trellis-core -- --ignored         # 在线元数据查询测试
script/icon.sh                                  # 从 assets/icon.svg 重新生成 AppIcon.icns
```

### 翻译

界面中的每个字符串都用英文编写，并包在 `t!("…")` 中；含有变量时使用 `tf!("… {n} …", n = …)`。英文原文就是 `app/locales/<code>.toml` 中的键。如果某种语言缺少代码用到的字符串、保留了不再使用的字符串，或丢掉了 `{占位符}`，`cargo test -p trellis-app` 就会失败。要新增一种语言，请添加对应文件，并在 `app/src/i18n.rs` 的 `LANGUAGES` 中加入一项。

每次推送和拉取请求时，CI 都会在 macOS、Linux 和 Windows 上运行 Clippy、测试并生成发布包（格式检查只在 Linux 上运行），并把各平台的安装包作为构建产物上传。
