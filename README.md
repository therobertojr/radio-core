# radio-core

Núcleo puro em Rust da automação de rádio — **Play It!** (playout/automação),
**Make It!** (grade musical e mapa comercial) e **Record It!** (gravação de
censura/auditoria e relatórios ECAD).

O `radio-core` é a camada que os três módulos partilham: parser do mapa
`.txt`, fila de execução, grade do dia, log de execução, cadastro de faixas
com hashes e validação ECAD. É **Rust puro, sem Tauri e sem chamada a API de
sistema operativo** — tudo o que depende da plataforma passa por um `trait`
(`AudioSink`, `Clock`). O runtime é 100% offline.

> Fonte da verdade do projeto: `guia-design-automacao-radio.md` (§§3, 5.1, 6,
> 8.4, 11). Em caso de conflito, o guia vence.

## O que este crate é — e o que não é

| É | Não é (ainda) |
|---|---|
| Parser do mapa/grade `.txt` | Motor de áudio (decode, ring buffer, crossfade) — Prompt 2 |
| Fila, grade, log de execução | Interface gráfica (os apps usam Tauri + React) |
| Hashes SHA-256/MD5 e validação ECAD | Exportador `.exp` definitivo — layout por confirmar (ver abaixo) |
| Esqueleto dos traits de áudio | Leitura de ficheiros de áudio ou acesso a hardware |

## Requisitos

- Rust estável (via `rustup`) — ver [docs/INSTALACAO.md](docs/INSTALACAO.md).
- Windows 10/11 ou Linux (Ubuntu/Debian primeiro). O CI testa os dois SOs.

## Começar

```bash
cargo test    # testes (parser + hashes)
cargo build   # compila a biblioteca
cargo clippy --all-targets -- -D warnings   # lint (avisos são erros no CI)
cargo fmt -- --check                         # formatação
```

Detalhes em [docs/EXECUCAO.md](docs/EXECUCAO.md).

## Usar como dependência

Por caminho (dentro do mesmo workspace):

```toml
[dependencies]
radio_core = { path = "../radio-core" }
```

Por git (o repositório remoto existe e é público):

```toml
[dependencies]
radio_core = { git = "https://github.com/therobertojr/radio-core", branch = "main" }
```

## Módulos

| Módulo | O que faz |
|---|---|
| `map_parser` | `parse_map` (mapa comercial) e `parse_grade_blocks` (grade semanal) a partir de `.txt`; `format_map` para a ida e volta |
| `track` | `Track` (metadados + ID3 do cadastro), `CuePoints` (pontos não-destrutivos), `compute_sha256`, `compute_md5`, `hash_file` |
| `queue` | `PlayQueue` (push/push_front/remove/skip/peek/next/clear) e `skip_missing` |
| `schedule` | `Schedule`/`Block` com modos `Fixo`, `Locked`, `Descarte` |
| `play_log` | `PlayLog`/`PlayLogEntry` — a fonte da verdade do que foi ao ar — com `to_csv()` |
| `ecad` | `EcadRecord`, `validate_ecad_record` e `to_exp_line` (ver aviso abaixo) |
| `audio` | **Esqueleto**: traits `AudioSink` e `Clock` |

## O contrato `.txt` (resumo)

Um ficheiro por dia, na pasta `Mapas/`; o operador monta-o no Bloco de Notas
se quiser — o Make It! é só um editor mais confortável do mesmo ficheiro.
Gramática completa em [docs/FORMATO-TXT.md](docs/FORMATO-TXT.md).

```text
# Comentário — linha que começa com # é ignorada
06:00 VH, 55, 23, VH, 62, 12, VH, 42, VHC, HC
06:15 VH, 45, HC, 18, 03, VHC, HC
08:00 VH, 23, 62, 12, 42, 55, VHC, HC
```

- Linhas vazias e `# comentário` são ignoradas; aceita `HH:MM` e `H:MM`.
- Um horário pode repetir-se; a ordem das linhas é a ordem de execução.
- Códigos reservados: `VH` (vinheta), `VHC` (vinheta de hora certa), `HC`
  (hora certa); `TEMP` foi descontinuado em 08/12/2026 (continua
  reservado, mas já não resolve — mapas com `TEMP` dão um aviso de
  validação). Códigos numéricos são comerciais
  (a pasta registada resolve código → ficheiro).
- `MUS:<codigo>`, `TRILHA:<codigo>` e `TEXTO:<codigo>`
  resolvem para as pastas `Musicas/`, `Trilhas/` e `Textos/`.
- Código desconhecido (ex.: `ZZ`) → erro de validação não-fatal com o nº da
  linha; o resto do mapa continua a ser lido.

Grade musical semanal (blocos):

```text
BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sem_repetir_artista_1h | META=sertanejo:40%,pop:30%,mpb:30%
BLOCO 09:00-12:00 | PASTA=Musicas_FM | REGRA=sorteio
```

Regras: `sorteio` | `sequencial` | `sem_repetir_2h` | `sem_repetir_artista_1h`.

## Fila: um ficheiro em falta nunca trava o ar

Se um item não tiver ficheiro, o motor salta o item, regista no log e segue
para o próximo. No `core` isto é o método `PlayQueue::skip_missing`: a
aplicação resolve código → ficheiro e passa um predicado; o `core` remove
os itens sem ficheiro e devolve-os para registo no log. O `core` nunca toca
no disco aqui.

## Hashes: SHA-256 é auditoria, MD5 é só compatibilidade

- **SHA-256** — hash de auditoria. Colisões intencionais são impraticáveis.
- **MD5** — só compatibilidade com sistemas antigos e deteção de
  duplicados. **Nunca usar MD5 como prova de integridade** (colisões
  conhecidas).
- **ID3 nunca é confiável sozinha**: é metadado declarativo — pode estar
  errado, vazio ou mentir. Guarda-se uma cópia dos campos ID3 no cadastro;
  o relatório cruza log + cadastro (ID3 + SHA-256) + gravação.
- O hash identifica o *ficheiro*, não o *áudio*: o mesmo spot re-exportado
  noutro bitrate tem outro hash. Ficheiro alterado desde o cadastro →
  assinalar no relatório com o hash antigo e o novo.

## ⚠️ ECAD `.exp` — layout por confirmar

**O layout real do ficheiro `.exp` ainda NÃO foi confirmado com o ECAD nem
com um ficheiro `.exp` real da emissora. Este crate NÃO inventa o layout
definitivo.**

`validate_ecad_record` já verifica os dados mínimos (título, artista,
duração). `to_exp_line` devolve sempre `Err` a explicar o bloqueio — de
propósito — até o layout ser confirmado e documentado em
[docs/FORMATO-ECAD.md](docs/FORMATO-ECAD.md). Não “completar” esta função a
adivinhar o formato: um `.exp` com o layout errado é pior do que nenhum
`.exp`.

## Áudio — esqueleto

`src/audio.rs` define apenas os traits `AudioSink` e `Clock`. O motor de
playout (decode com Symphonia, ring buffer, crossfade) é o Prompt 2 do
roteiro (guia §8.4). A regra que já vale desde já:

> **O callback de áudio nunca aloca, nunca faz lock, nunca lê ficheiros —
> só drena um ring buffer.**

## Estrutura

```text
radio-core/
  Cargo.toml
  Cargo.lock            ← versionado de propósito (ver “Cargo.lock” abaixo)
  LICENSE               ← MIT
  README.md
  .github/workflows/ci.yml   ← testes + clippy no Ubuntu e no Windows
  src/
    lib.rs              ← módulos e re-exports
    map_parser.rs       ← mapa .txt + grade (BLOCO)
    track.rs            ← faixas, CuePoints, SHA-256/MD5
    queue.rs            ← PlayQueue
    schedule.rs         ← Schedule/Block (Fixo/Locked/Descarte)
    play_log.rs         ← log de execução + CSV
    ecad.rs             ← validação ECAD (.exp por confirmar)
    audio.rs            ← esqueleto: AudioSink, Clock
  tests/
    map_parser_tests.rs ← os 5 casos mínimos + blocos da grade
    track_tests.rs      ← SHA-256/MD5 de bytes conhecidos
  fixtures/
    exemplo-mapa-2026-12-08-seg.txt   ← exemplo 06:00–08:00
    grade-seg.txt                     ← exemplo BLOCO
  docs/
    INSTALACAO.md  EXECUCAO.md  ARQUITETURA.md
    FORMATO-TXT.md  FORMATO-ECAD.md
```

## Cargo.lock

O `Cargo.lock` deste crate **é versionado de propósito**, embora seja uma
biblioteca: fixa as versões exatas das dependências para builds
reprodutíveis no Windows e no Linux (o CI testa os dois SOs). Não o apagar
nem o pôr no `.gitignore`. Nota: `thiserror` não foi incluído — não foi
preciso nesta fatia (os erros usam `ParseError`/`String`/`io::Result`);
será avaliado quando surgir um tipo de erro próprio do crate.

## Dependências

Mínimas, só estas: `sha2`, `md-5`, `serde` (+ derive), `serde_json`. Nada de
`cpal`/`symphonia` neste scaffold — o motor de áudio é o Prompt 2.

## Documentação

- [docs/INSTALACAO.md](docs/INSTALACAO.md) — instalar o Rust (Windows e Linux)
- [docs/EXECUCAO.md](docs/EXECUCAO.md) — testar, compilar, usar como dependência
- [docs/ARQUITETURA.md](docs/ARQUITETURA.md) — camadas e regras de design
- [docs/FORMATO-TXT.md](docs/FORMATO-TXT.md) — gramática do mapa/grade `.txt`
- [docs/FORMATO-ECAD.md](docs/FORMATO-ECAD.md) — estado do layout `.exp`

## Licença

MIT — ver [LICENSE](LICENSE).
