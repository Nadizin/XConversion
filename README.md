# XConversion

Conversor universal de arquivos **100% em Rust** inspirado na praticidade instantânea do **FileConverter** e na modularidade de motores sob demanda do **Filee** — feito para ser ultraleve, com **0 MB de memória em segundo plano**, tema **AMOLED preto e branco** e suporte real a GPUs modernas como a **NVIDIA RTX 5060 (Blackwell)**.

## Por que o XConversion existe?

1. **Zero processo em segundo plano:** diferente de apps residentes com bandeja/atalho global, nada fica aberto consumindo RAM. A extensão de menu de contexto só carrega sob demanda quando você clica com o botão direito e dispara o `xconversion`, que converte e fecha.
2. **Aceleração Universal Multi-GPU (NVIDIA, AMD, Intel & Windows MF):**
   - Baixa automaticamente sob demanda um **FFmpeg moderno (9.1+ no Windows / master GPL no Linux)** em vez de depender de binários antigos de 2023.
   - **Detecção automática multi-GPU + probe real de 2 frames:**
     - **NVIDIA (Windows & Linux):** `h264_nvenc`, `hevc_nvenc`, `av1_nvenc` (RTX 20/30/40/50 Blackwell, GTX 16+)
     - **AMD Radeon (Windows & Linux):** `h264_amf`, `hevc_amf`, `av1_amf` (RX 500/5000/6000/7000/9000 & Ryzen iGPU) + `VAAPI` no Linux (`/dev/dri/renderD*`)
     - **Intel (Windows & Linux):** `h264_qsv`, `hevc_qsv`, `av1_qsv`, `vp9_qsv` (Intel Arc A/B, Core Ultra, Iris Xe, UHD) + `VAAPI` no Linux
     - **Windows MediaFoundation (Universal):** `h264_mf`, `hevc_mf` como aceleração de fallback em hardware para qualquer GPU WDDM compatível
   - **Seletor de GPU Preferida:** na aba **Application**, você pode deixar em `Auto (Melhor GPU)` ou fixar `NVIDIA`, `AMD` ou `Intel` em sistemas híbridos/multi-GPU.
   - Usa **`-progress pipe:1`** com drenagem assíncrona separada de `stdout` e `stderr`, eliminando deadlocks de buffer que congelavam a barra de progresso no meio.
   - **Compatibilidade máxima H.264:** `To Mp4` e `To Mkv` garantem saída em **H.264 8-bit (`yuv420p`, profile `high`) + AAC + `+faststart`**, transcodificando automaticamente vídeos vindos em **H.265/HEVC**, **AV1**, **VP9** ou **10-bit** para máxima compatibilidade com qualquer app/player/editor.
   - **Submenu & Presets completos estilo File Converter (Vídeo + Áudio + Imagem):**
     - **Vídeo & Áudio:** `To Mkv`, `To Mp4`, **`To Mp4 (low quality) → [Alto, Medio, Baixo]`** (3 níveis de compressão editáveis + opção de **Limite de Tamanho Máximo (MB)** em qualquer preset de vídeo), `To Webm`, `To Ogv`, `To Avi`, `To Gif`, `To Gif (low quality)`, `To Ogg`, `To Flac`, `To Wav`, `To Mp3`, `To Aac`.
     - **Imagens (100% nativo em Rust, instantâneo sem FFmpeg):** `To Png`, `To Webp`, `To Avif`, `To Jpg`, `To Jpg (low quality)`, `To Ico`, `To Bmp`, `To Tiff` (com entrada inclusive para `.svg`).
     - **Subpastas organizadas:** `Scale 75%`, `Scale 50%`, `Scale 25%`, `Scale 720p`, `Scale 1080p`, `Rotate left`, `Rotate right` e `Configure presets...`.
   - **Smart Remux seguro:** só faz `-c copy` instantâneo quando a entrada já é estritamente **H.264 8-bit + AAC/MP3** (e sem redução de qualidade/escala/rotação).
   - **Extras & Codecs Sob Demanda (Opcional nas Configurações):** por padrão, mantém apenas Vídeo, Áudio e Imagem para não poluir seu menu. Na aba **Extras & Codecs** você pode baixar/ativar quando quiser:
     - **Texto, Markdown & Documentos (Pandoc):** `MD`, `TXT`, `HTML`, `DOCX`, `EPUB`, `ODT`, `RTF`
     - **Dados & Configurações (Rust Nativo):** `JSON`, `YAML`, `TOML`, `CSV`
     - **Arquivos Compactados (Rust Nativo):** `ZIP`, `TAR.GZ`, `7Z`
     - **Office & PDF:** Imagem → PDF nativo em Rust + documentos Office via LibreOffice (`PDF`, `DOCX`, `XLSX`, `PPTX`)
   - **Fallback automático para CPU:** se qualquer vídeo/filtro incompatível falhar na GPU, o motor cai automaticamente para `libx264`/`libx265`/`libsvtav1` sem interromper seu lote.
3. **Interface AMOLED Nativa (`iced` + `tiny-skia`):** abre instantaneamente (~30–50 ms), usa ~15–25 MB de RAM enquanto converte e não disputa contexto/VRAM da GPU com o NVENC.
4. **Multiplataforma (Windows + Linux):**
   - **Windows 11 / 10:** DLL COM nativa em Rust (`xconversion_shell.dll`, `IExplorerCommand`) para o menu moderno do Windows 11 + fallback clássico automático no Registro (`HKCU`, sem admin).
   - **Linux:** integração nativa sem daemon para **KDE Dolphin** (ServiceMenu), **GNOME Nautilus** (Scripts) e **Cinnamon Nemo** (Actions), com suporte a **NVENC** e **VAAPI**.

---

## Estrutura do Projeto

- `crates/xconversion-core`: presets TOML, detecção real de GPU, downloader sob demanda de FFmpeg, motor assíncrono de conversão + Smart Remux, e instalador de menu de contexto Windows/Linux.
- `crates/xconversion-ui`: binário principal (`xconversion`) com interface AMOLED em `iced` (popup compacto ao converter via menu direito + painel completo de presets/GPU/sistema).
- `crates/xconversion-shell`: DLL COM nativa (`xconversion_shell.dll`) para o menu moderno do Windows 11.
- `crates/xconversion-cli`: CLI (`xconversion-cli`) para diagnósticos (`doctor`), scripts e automação.

---

## Instalação Rápida

### Windows 11 / 10
1. Baixe **`XConversion-Setup-windows-x86_64.exe`** na aba **Releases**.
2. Dê dois cliques e avance (**Instalar**) — o setup instala como um programa nativo do Windows (com ícone próprio, Menu Iniciar, *Aplicativos Instalados* e desinstalador limpo) e **já registra automaticamente o menu do botão direito**.
3. Clique com o botão direito em qualquer vídeo, áudio ou imagem → **XConversion**.
   - *Dica Windows 11:* com o **Modo de Desenvolvedor** ativo nas Configurações do Windows, o instalador também registra automaticamente o **Sparse MSIX Package** para o submenu aparecer direto no primeiro clique do menu moderno do Windows 11 (além do menu clássico que já funciona automaticamente).

### Linux
1. Baixe `XConversion-linux-x86_64.tar.gz` na aba **Releases**.
2. Extraia e rode:
   ```bash
   chmod +x install-linux.sh
   ./install-linux.sh
   ```
3. O submenu **XConversion** ficará disponível no **Dolphin**, **Nautilus** e **Nemo**.

---

## Compilar localmente

```bash
cargo build --release --workspace
```

Para testar a GPU e baixar o motor FFmpeg via CLI:
```bash
cargo run --release -p xconversion-cli -- install-engine
cargo run --release -p xconversion-cli -- doctor --reprobe
```
