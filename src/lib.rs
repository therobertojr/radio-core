//! `radio_core` — núcleo puro em Rust da automação de rádio.
//!
//! Serve os três módulos do projeto — **Play It!** (playout/automação),
//! **Make It!** (grade musical e mapa comercial) e **Record It!**
//! (gravação de censura/auditoria e relatórios ECAD) — com o mesmo código.
//!
//! # Regras duras (guia §3.2)
//!
//! - Este crate é **Rust puro**: nunca importa Tauri nem chama API de
//!   sistema operativo diretamente. Tudo o que depende da plataforma passa
//!   por um `trait` ([`audio::AudioSink`], [`audio::Clock`]).
//! - O runtime é **100% offline**: nenhuma chamada de rede.
//! - A falha de um ficheiro **nunca** para o ar: o item é saltado e
//!   registado (ver [`queue::PlayQueue::skip_missing`]).
//! - O ficheiro `.txt` é o contrato: o parser ([`map_parser`]) implementa
//!   a gramática de `docs/FORMATO-TXT.md`, partilhada pelo Play It! e pelo
//!   Make It!.
//!
//! # Módulos
//!
//! | Módulo | Responsabilidade |
//! |---|---|
//! | [`map_parser`] | Parser do mapa comercial e da grade musical em `.txt` |
//! | [`codigos`] | Códigos personalizáveis (`VH`/`VHC`/`HC`/`TEMP` + `VHTV`, …) |
//! | [`track`] | Cadastro de faixas, pontos não-destrutivos, SHA-256/MD5 |
//! | [`queue`] | Fila de execução (`PlayQueue`) |
//! | [`schedule`] | Blocos operacionais (`FIXO` / `LOCKED` / `DESCARTE`) |
//! | [`play_log`] | Log de execução — a fonte da verdade do que foi ao ar |
//! | [`ecad`] | Validação de registos ECAD (exportador `.exp` por confirmar) |
//! | [`audio`] | **Esqueleto**: traits `AudioSink` e `Clock` (motor de áudio é o Prompt 2) |

pub mod audio;
pub mod codigos;
pub mod ecad;
pub mod map_parser;
pub mod play_log;
pub mod queue;
pub mod schedule;
pub mod track;

pub use audio::{AudioSink, Clock};
pub use codigos::{
    validar_codigo, CodigoPersonalizado, ModoResolucao, RegistroCodigos, TipoCodigo,
    CODIGOS_RESERVADOS, TAMANHO_MAXIMO_CODIGO,
};
pub use ecad::{to_exp_line, validate_ecad_record, EcadRecord};
pub use map_parser::{
    format_map, map_to_json, parse_grade_blocks, parse_map, parse_map_com_registro, GradeBlock,
    GradeMeta, GradeRule, MapEntry, MapFile, MapItem, MapItemKind, ParseError,
};
pub use play_log::{PlayLog, PlayLogEntry};
pub use queue::{PlayQueue, QueueItem, QueueItemKind, QueueOrigin};
pub use schedule::{Block, BlockMode, Schedule};
pub use track::{compute_md5, compute_sha256, hash_file, CuePoints, Track};
