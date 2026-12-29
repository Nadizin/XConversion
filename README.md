<a id="readme-top"></a>

[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Rust][rust-shield]][rust-url]

<br />
<div align="center">
  <a href="https://github.com/Nadizin/XConversion">
    <img src="packaging/assets/icon_256.png" alt="Logo XConversion" width="80" height="80">
  </a>

  <h3 align="center">XConversion</h3>

  <p align="center">
    Conversor e compactador universal de arquivos em Rust (Windows, Linux e Android) com tema AMOLED, 0 MB em segundo plano e aceleração multi-GPU.
    <br />
    <a href="https://github.com/Nadizin/XConversion/releases"><strong>Baixar versão pronta »</strong></a>
    <br />
    <br />
    <a href="https://github.com/Nadizin/XConversion/issues/new?labels=bug">Reportar Bug</a>
    &middot;
    <a href="https://github.com/Nadizin/XConversion/issues/new?labels=enhancement">Sugerir Melhoria</a>
  </p>
</div>

<details>
  <summary>Índice</summary>
  <ol>
    <li>
      <a href="#sobre-o-projeto">Sobre o Projeto</a>
      <ul>
        <li><a href="#funcionalidades">Funcionalidades</a></li>
        <li><a href="#feito-com">Feito Com</a></li>
      </ul>
    </li>
    <li>
      <a href="#comecando">Começando</a>
      <ul>
        <li><a href="#pre-requisitos">Pré-requisitos</a></li>
        <li><a href="#instalacao">Instalação</a></li>
      </ul>
    </li>
    <li><a href="#uso">Uso</a></li>
    <li><a href="#estrutura-do-projeto">Estrutura do Projeto</a></li>
    <li><a href="#licenca">Licença</a></li>
    <li><a href="#contato">Contato</a></li>
  </ol>
</details>

## Sobre o Projeto

<p align="center">
  <img src="packaging/assets/screenshot-ui.png" alt="XConversion Desktop" height="390">&nbsp;&nbsp;
  <img src="packaging/assets/screenshot-android.png" alt="XConversion Android" height="390">
</p>

<details>
  <summary>Ver mais capturas de tela (Desktop)</summary>
  <br />
  <table>
    <tr>
      <td align="center">
        <img src="packaging/assets/screenshot-converter.png" alt="Aba Converter" width="440"><br />
        <sub><strong>Converter</strong></sub>
      </td>
      <td align="center">
        <img src="packaging/assets/screenshot-compactor.png" alt="Aba Compactor" width="440"><br />
        <sub><strong>Compactor</strong></sub>
      </td>
    </tr>
    <tr>
      <td colspan="2" align="center">
        <img src="packaging/assets/screenshot-settings.png" alt="Aba Configurações" width="600"><br />
        <sub><strong>Configurações (Geral e Extras &amp; Codecs)</strong></sub>
      </td>
    </tr>
  </table>
</details>

O **XConversion** é um conversor e compactador universal de arquivos escrito em **Rust**, com interface **AMOLED preto e branco** no Desktop (Windows e Linux, via `iced`) e no Android (via `eframe`/`egui`).

No Desktop, o foco é não deixar processos ocupando memória na bandeja do sistema. A extensão do menu de contexto só aciona o `xconversion` quando você escolhe uma ação em um arquivo, realiza a conversão ou compactação e fecha a janela ao terminar.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Funcionalidades

- **Aba Converter com filtro dinâmico (Desktop e Android)**: ao abrir a aba sem arquivos, o programa mostra apenas a área para selecionar um ou vários arquivos (no Desktop também aceita pastas e arrastar e soltar). Depois da escolha, aparecem apenas os formatos de saída compatíveis com o lote inteiro (um `.png`, por exemplo, lista só formatos de imagem e GIF, nunca áudio). Lotes mistos incompatíveis (como `.png` e `.mp3` juntos) exibem um aviso e bloqueiam a execução até remover o arquivo divergente, e formatos sem preset ativo indicam os pacotes extras correspondentes.
- **Compactor integrado**: compactação local em lote para vídeo, imagem, áudio, PDF, documentos (recompressão de mídia em DOCX, PPTX, XLSX e EPUB, além de minificação de SVG e JSON) e arquivos compactados (`.zst`, `.7z`, `.zip`, `.xz`, `.br`, `.gz`, `.bz2`, `.tar.zst`, `.tar.xz`, `.tar.gz` e modo de extração). Traz 6 modos (Sem perda, Visual intacto, Equilibrado, Alta, Agressivo e Manual), limite máximo de tamanho em MB (atalhos de 8 MB Discord, 10 MB, 16 MB WhatsApp, 25 MB Email, 50 MB ou valor personalizado), opção de manter o arquivo original caso não haja redução e atalhos para enviar arquivos entre Converter e Compactor.
- **Motor Rust nativo (0 MB extra)**: converte na hora, sem depender de binários externos, imagens (PNG, JPG, WebP, ICO, BMP, TIFF, TGA, QOI, DDS, EXR, SVG e arquivos RAW como ARW, CR2, NEF, RAF e DNG), PDF multipágina para imagem ou imagem para PDF, dados estruturados (JSON, YAML, TOML e CSV) e arquivos compactados (ZIP, TAR.GZ e 7Z).
- **Aceleração multi-GPU e FFmpeg**: detecta e testa 2 frames reais em **NVIDIA** (`h264_nvenc`, `hevc_nvenc`, `av1_nvenc`), **AMD Radeon** (`h264_amf`, `hevc_amf`, `av1_amf`, `VAAPI`), **Intel** (`h264_qsv`, `hevc_qsv`, `av1_qsv`, `vp9_qsv`, `VAAPI`) e **Windows MediaFoundation** (`h264_mf`, `hevc_mf`), com fallback automático para CPU. No Desktop o FFmpeg é baixado sob demanda; no Android ele vem embutido no APK universal (`arm64-v8a` e `armeabi-v7a`) para uso offline. Inclui Smart Remux, saída H.264 8-bit (`yuv420p`) com AAC e `+faststart`, GIF em duas passagens e leitura assíncrona separada de `stdout` e `stderr` via `-progress pipe:1`.
- **Menu de contexto nativo (Windows e Linux)**: registra a extensão COM do Windows 11 e o menu clássico via HKCU (sem exigir privilégios de administrador), além de suporte a KDE Dolphin, GNOME Nautilus e Nemo no Linux, com presets de conversão e atalhos rápidos do Compactor.
- **Editor de presets e Configurações unificadas**: no Desktop, o editor em 3 colunas permite criar, duplicar, reordenar e ajustar presets sincronizados com o menu de contexto. A aba **Configurações** reúne a seção **Geral** (idioma, menu de contexto, motores e escolha de GPU) e **Extras & Codecs** sob demanda (Pandoc para textos e documentos, dados estruturados, arquivos compactados e Office/PDF via Rust nativo com LibreOffice). No Android, a aba **Ajustes** separa idioma, arquivos, Compactor, gerenciamento de formatos por categoria e status dos motores, salvando as saídas em `Downloads/XConversion`.
- **Português (BR) e English**: detecta o idioma do sistema automaticamente no Windows, no Linux e no Android, com opção de troca manual nas configurações.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Rust][rust-shield]][rust-url]
* [![Iced][iced-shield]][iced-url]
* [![egui][egui-shield]][egui-url]
* [![FFmpeg][ffmpeg-shield]][ffmpeg-url]
* [![Android][android-shield]][android-url]

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

### Pré-requisitos

- **Uso pronto**: Windows (x64), Linux (x64) ou Android 7.0+ (API 24+).
- **Compilar do código-fonte**: Rust e Cargo instalados. No Linux, instale também as bibliotecas de desenvolvimento:
  ```bash
  sudo apt-get install -y pkg-config liblzma-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev libfontconfig1-dev libgtk-3-dev
  ```

### Instalação

**Opção 1: baixar versão pronta**

Baixe o pacote para a sua plataforma na aba [Releases](https://github.com/Nadizin/XConversion/releases):
- **Windows**: instalador `XConversion-Setup-windows-x86_64.exe` ou versão portátil `XConversion-windows-x86_64-portable.zip`.
- **Linux**: `XConversion-linux-x86_64.tar.gz` (descompacte e execute `./install-linux.sh` para instalar os binários e registrar o menu de contexto).
- **Android**: `XConversion_<versao>_android-universal.apk` (compatível com `arm64-v8a` e `armeabi-v7a`, com FFmpeg incluso).

**Opção 2: compilar do código-fonte**

```bash
git clone https://github.com/Nadizin/XConversion.git
cd XConversion
cargo build --release -p xconversion-ui -p xconversion-cli
```

No Windows, inclua `-p xconversion-shell` caso queira compilar também a DLL do menu de contexto.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

- **Menu de contexto (Windows e Linux)**: clique com o botão direito em qualquer arquivo suportado e escolha o formato de destino ou um atalho de compactação. A janela de progresso abre, processa localmente e fecha ao concluir (com opção de manter aberta).
- **Aplicativo Desktop**: organizado em 4 abas: **Presets de Conversão** (editor em 3 colunas), **Converter** (seleção de arquivos ou pastas com formatos filtrados automaticamente), **Compactor** (redução de tamanho por modo ou limite em MB) e **Configurações** (**Geral** e **Extras & Codecs**).
- **Aplicativo Android**: 3 abas na barra inferior (**Converter**, **Compactor** e **Ajustes**). Todos os arquivos gerados são exportados para `Downloads/XConversion/`.
- **Linha de comando (`xconversion-cli`)**:
  ```bash
  xconversion-cli presets
  xconversion-cli doctor --reprobe
  xconversion-cli convert -p to-mp4 video.mkv
  xconversion-cli extras list
  xconversion-cli install-menu
  ```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── .github/workflows/          # Workflow de build e release (Windows, Linux e Android)
├── crates/
│   ├── xconversion-core/       # Núcleo de conversão, FFmpeg, multi-GPU, presets e i18n
│   ├── xcompactor-core/        # Núcleo de compactação (vídeo, imagem, áudio, PDF, docs e arquivos)
│   ├── xconversion-ui/         # Interface Desktop AMOLED (iced)
│   ├── xconversion-android/    # Interface Android AMOLED (eframe/egui) e ponte JNI
│   ├── xconversion-cli/        # Ferramenta de linha de comando
│   └── xconversion-shell/      # Extensão COM do menu de contexto do Windows 11
├── packaging/                  # Ícones, captura de tela, Inno Setup, AppX e script Linux
└── Cargo.toml                  # Definição do workspace Cargo
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Licença

Projeto pessoal sem arquivo de licença definido no repositório. Consulte o autor antes de redistribuir.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Contato

Nadizin - [GitHub](https://github.com/Nadizin)

Link do Projeto: [https://github.com/Nadizin/XConversion](https://github.com/Nadizin/XConversion)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

<!-- MARKDOWN LINKS & IMAGES -->
[stars-shield]: https://img.shields.io/github/stars/Nadizin/XConversion.svg?style=for-the-badge
[stars-url]: https://github.com/Nadizin/XConversion/stargazers
[issues-shield]: https://img.shields.io/github/issues/Nadizin/XConversion.svg?style=for-the-badge
[issues-url]: https://github.com/Nadizin/XConversion/issues
[rust-shield]: https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org/
[iced-shield]: https://img.shields.io/badge/Iced-333333?style=for-the-badge&logo=rust&logoColor=white
[iced-url]: https://iced.rs/
[egui-shield]: https://img.shields.io/badge/egui-1A1A1A?style=for-the-badge&logo=rust&logoColor=white
[egui-url]: https://www.egui.rs/
[ffmpeg-shield]: https://img.shields.io/badge/FFmpeg-007808?style=for-the-badge&logo=ffmpeg&logoColor=white
[ffmpeg-url]: https://ffmpeg.org/
[android-shield]: https://img.shields.io/badge/Android-3DDC84?style=for-the-badge&logo=android&logoColor=black
[android-url]: https://developer.android.com/
[product-screenshot]: packaging/assets/screenshot-ui.png
[repo-url]: https://github.com/Nadizin/XConversion
