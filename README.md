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
    Conversor universal de arquivos em Rust (Windows e Linux) com 0 MB em segundo plano e aceleração multi-GPU.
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

[![XConversion Screenshot][product-screenshot]](https://github.com/Nadizin/XConversion)

O **XConversion** é um conversor universal de arquivos escrito em **Rust**, com tema **AMOLED preto e branco** e foco em não gastar memória à toa: nenhum serviço fica rodando na bandeja. A extensão do menu de contexto só carrega quando você clica com o botão direito em um arquivo, abre o `xconversion`, converte e fecha.

O que ele traz por baixo dos panos:
- **Aceleração multi-GPU**: detecta automaticamente e testa 2 frames reais em **NVIDIA** (`h264_nvenc`, `hevc_nvenc`, `av1_nvenc`), **AMD Radeon** (`h264_amf`, `hevc_amf`, `av1_amf`, `VAAPI`), **Intel** (`h264_qsv`, `hevc_qsv`, `av1_qsv`, `vp9_qsv`, `VAAPI`) e **Windows MediaFoundation** (`h264_mf`, `hevc_mf`). Na aba **Application**, você pode deixar em `Auto (Melhor GPU)` ou escolher uma GPU específica.
- **FFmpeg atualizado sob demanda**: baixa automaticamente um FFmpeg recente (9.1+ no Windows / master GPL no Linux), evitando problemas com binários antigos.
- **Progresso sem travamentos**: usa `-progress pipe:1` com leitura assíncrona separada de `stdout` e `stderr`, o que evita bloqueios de buffer no meio da conversão.
- **Saída compatível**: `To Mp4` e `To Mkv` geram H.264 8-bit (`yuv420p`, profile `high`) com AAC e `+faststart`.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Rust][rust-shield]][rust-url]
* [![FFmpeg][ffmpeg-shield]][ffmpeg-url]

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

### Pré-requisitos

- Windows (x64) ou Linux (x64).
- Para compilar manualmente: Rust e Cargo instalados.

### Instalação

**Opção 1: baixar binário**
Baixe a versão mais recente na aba [Releases](https://github.com/Nadizin/XConversion/releases).

**Opção 2: compilar do código-fonte**
```bash
git clone https://github.com/Nadizin/XConversion.git
cd XConversion
cargo build --release
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

Clique com o botão direito em qualquer mídia ou arquivo suportado pelo menu de contexto do sistema e escolha o formato de destino, ou abra o aplicativo diretamente para ajustar presets e selecionar a GPU preferida na aba **Application**.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── crates/      # Workspace Rust com núcleo de conversão, UI e extensão de contexto
├── packaging/   # Ícones, captura de tela, manifestos e scripts de empacotamento Windows/Linux
└── Cargo.toml   # Definição do workspace Cargo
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
[ffmpeg-shield]: https://img.shields.io/badge/FFmpeg-007808?style=for-the-badge&logo=ffmpeg&logoColor=white
[ffmpeg-url]: https://ffmpeg.org/
[product-screenshot]: packaging/assets/screenshot-ui.png
