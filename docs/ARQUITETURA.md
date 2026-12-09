# Arquitetura — radio-core

## Posição no sistema

O `radio-core` é a camada do meio do projeto (guia §3.2). A UI
(React/TypeScript, nos apps Tauri) só desenha estado; os comandos Tauri
são finos e delegam no `core`; os adaptadores de plataforma (áudio,
ficheiros) ficam atrás de `trait`s.

```text
┌─────────────────────────────────────────────────────────┐
│  UI — React/TS (Play It! / Make It! / Record It!)       │  ← só desenha estado
├─────────────────────────────────────────────────────────┤
│  Tauri commands (IPC fino) — play, pause, skip, cue...  │  ← sem lógica de rádio aqui
├─────────────────────────────────────────────────────────┤
│  radio-core (Rust puro, sem Tauri, sem SO)              │
│   • map_parser  • queue  • schedule  • play_log         │
│   • track (ID3 + hash)  • ecad  • audio (esqueleto)     │
├─────────────────────────────────────────────────────────┤
│  Adaptadores de plataforma (AudioSink / Clock)          │
│   Windows: WASAPI  •  Linux: ALSA/Pulse/PipeWire       │
└─────────────────────────────────────────────────────────┘
  Disco:  SQLite (índice)  +  pastas de áudio (verdade)  +  .txt (mapas/grades)
```

## Módulos

| Módulo | Responsabilidade | Depende de |
|---|---|---|
| `map_parser` | Ler mapa comercial e grade semanal em `.txt`; escrever o mapa de volta (`format_map`) | só `std` + `serde` |
| `track` | Faixas, pontos não-destrutivos, SHA-256/MD5 | `sha2`, `md-5` |
| `queue` | Fila de execução; saltar itens sem ficheiro | só `std` + `serde` |
| `schedule` | Blocos do dia (`Fixo`/`Locked`/`Descarte`) | só `std` + `serde` |
| `play_log` | Log de execução + exportação CSV | `queue` (origem) |
| `registro_ficheiros` | Cadastro de ficheiros: tipo, código único, validade (`registos.json`); rodízio só entre válidos | só `std` + `serde` |
| `ecad` | Validação de registos ECAD; `.exp` por confirmar | só `std` + `serde` |
| `audio` | **Esqueleto**: traits `AudioSink` e `Clock` | nada |

## Regras de design (não-negociáveis)

1. **O `core` nunca importa Tauri nem chama API de SO diretamente** —
   tudo passa por um `trait` (`AudioSink`, `Clock`, e no futuro
   `FileStore`). É isto que permite testar o `core` sem hardware e
   usá-lo nos três módulos.
2. **O callback de áudio nunca aloca, nunca faz lock, nunca lê
   ficheiros — só drena um ring buffer.** A descodificação corre noutra
   thread; a próxima faixa é pré-carregada (gapless). Esta regra já está
   documentada em `src/audio.rs`, embora o motor só chegue no Prompt 2.
3. **Um único caminho canónico por ação** (ex.: “inserir na fila”) — UI,
   botoneira, mapa e rede chamam o mesmo comando.
4. **Estado persistido em SQLite + ficheiros `.txt`/`.json` legíveis por
   humanos.** Nunca um formato binário proprietário como única fonte da
   grade. O `.txt` é o contrato; a GUI é opcional.
5. **Falha de um ficheiro nunca para o ar**: salta o item, regista no
   log, segue para o próximo (`PlayQueue::skip_missing`). Silêncio > N
   segundos dispara a fila de emergência e regista alerta.
6. **Runtime 100% offline**: nenhuma chamada de rede, nenhuma telemetria.
   Auditar o `Cargo.toml` em cada fatia.

## Dados

O modelo mínimo (guia §7) vive em SQLite nos apps; o `core` define as
estruturas em memória que o espelham:

- `Track` ↔ tabela `tracks` (ID3 do cadastro + `sha256`/`md5`).
- `CuePoints` ↔ tabela `cue_points` (pontos não-destrutivos).
- `PlayLogEntry` ↔ tabela `play_log` (fonte da verdade do Record It!).
- `MapFile`/`GradeBlock` ↔ ficheiros `.txt` (a verdade da grade; a
  tabela `schedules` é só índice/cache).

## O que falta (roteiro, guia §8.4)

| Passo | Estado |
|---|---|
| Scaffold + parser `.txt` + testes | feito (71 testes no `radio-core`) |
| Motor de playout (Prompt 2): decode Symphonia, ring buffer, crossfade, `AudioSink` real com `cpal` | feito; refinamentos na Fase 0 do plano de execução (agendador por relógio, AU-C5/AU-C6) |
| UI Play It! | feita; pendências na Fase 0 (seletor do mapa do dia, AU-C1; login, AU-C3) |
| Make It! (editor dos mesmos `.txt`) | feito; pendência na Fase 0 (validação com códigos personalizados, AU-C4) |
| Record It!: gravação + relatório + comprovante | gravação feita; relatório de auditoria em CSV feito; exportação `.exp` do ECAD **em pausa** por decisão da emissora (08/12/2026) — o layout `.exp` continua por confirmar com o ECAD |
| Empacotamento (`.msi`/`.deb`) e teste de estúdio | `.msi` e `.deb` gerados pelo CI (Windows + Linux, verdes); AppImage removido por decisão D4; teste de estúdio no PC da emissora pendente |

## Decisões desta fatia

- **Dependências mínimas**: só `sha2`, `md-5`, `serde` (+ derive) e
  `serde_json`. `thiserror` não foi preciso (os erros usam `ParseError`,
  `String` e `io::Result`) e por isso não foi incluído.
- **`Track::id` é `String`**: identificador opaco decidido pela
  aplicação (UUID ou id de SQLite) — o `core` não impõe formato.
- **Erros do parser são sempre não-fatais** nesta versão (`fatal: false`):
  um código desconhecido ou uma linha mal formada nunca impede a leitura
  do resto do mapa. O campo `fatal` existe para a API futura.
- **`to_exp_line` devolve sempre `Err`** até o layout `.exp` ser
  confirmado — decisão deliberada, documentada em `docs/FORMATO-ECAD.md`.
- **Comentários do `.txt` não são guardados no `MapFile`**: o parser
  ignora-os por especificação; a preservação de comentários pertence ao
  editor (Make It!). O `format_map` garante a ida e volta de ordem e
  itens.
- **`Cargo.lock` versionado** (ver README.md): builds reprodutíveis nos
  dois SOs.
