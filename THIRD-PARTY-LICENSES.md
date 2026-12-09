# Licenças de terceiros

O `radio-core` é distribuído sob a licença MIT (ver `LICENSE`,
copyright Roberto Oliveira de Lima Junior). Os componentes abaixo são
dependências do núcleo e têm licenças próprias que exigem atribuição.
O binário `ffmpeg` não é embutido neste repositório: ele é empacotado
como sidecar pelas apps (Play It!, Make It!, Record It!) — ver o
`THIRD-PARTY-LICENSES.md` de cada app.

## Symphonia 0.5.5 — Mozilla Public License 2.0 (MPL-2.0)

Biblioteca Rust de decodificação de áudio (MP3, FLAC, AAC-LC, Vorbis,
WAV, MP4/M4A). A MPL-2.0 exige preservar os avisos de copyright e da
licença nos arquivos da Symphonia; o código da suíte não modifica a
Symphonia.

- Origem: <https://github.com/pdeljanov/Symphonia>
- Texto completo da MPL-2.0: <https://www.mozilla.org/en-US/MPL/2.0/>

## cpal 0.15.3 — Apache License 2.0

Biblioteca Rust de captura e reprodução de áudio (WASAPI no Windows,
ALSA no Linux).

- Origem: <https://github.com/RustAudio/cpal>
- Texto completo da Apache-2.0: <https://www.apache.org/licenses/LICENSE-2.0>
