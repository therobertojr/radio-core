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
//! | [`codigos`] | Códigos personalizáveis (`VH`/`VHC`/`HC` + `VHTV`, …) |
//! | [`track`] | Cadastro de faixas, pontos não-destrutivos, SHA-256/MD5 |
//! | [`queue`] | Fila de execução (`PlayQueue`) |
//! | [`schedule`] | Blocos operacionais (`FIXO` / `LOCKED` / `DESCARTE`) |
//! | [`play_log`] | Log de execução — a fonte da verdade do que foi ao ar |
//! | [`ecad`] | Validação de registos ECAD (exportador `.exp` por confirmar) |
//! | [`audio`] | **Esqueleto**: traits `AudioSink` e `Clock` (motor de áudio é o Prompt 2) |
//! | [`cue`] | Pré-escuta (CUE): ouvir um ficheiro sem ir ao ar, canal separado do playout |
//! | [`decode`] | Decodificação de ficheiros de áudio para PCM (Symphonia primeiro; Opus/WMA pedem fallback externo) |
//! | [`resolver`] | Resolução código → ficheiro nas pastas registadas |
//! | [`registro_ficheiros`] | Cadastro de ficheiros: tipo, código único e validade |
//! | [`ring`] | Ring buffer SPSC para o callback de áudio (só drena) |
//! | [`engine`] | Motor de playout (fila, crossfade, silêncio, emergência) |
//! | [`agendador`] | Agendador por relógio: minutos de agenda, FIXO/DESCARTE, grade do dia |
//! | [`recorder`] | Gravação do mix bus em WAV, com corte e SHA-256 |
//! | [`relatorio`] | Relatórios do log (músicas, spots, auditoria agregada por ficheiro em CSV) |

pub mod agendador;
pub mod audio;
pub mod clientes;
pub mod codigos;
pub mod contratos;
pub mod cue;
pub mod decode;
pub mod ecad;
pub mod engine;
pub mod etiquetas;
pub mod ffmpeg;
pub mod map_parser;
pub mod operadores;
pub mod play_log;
pub mod queue;
pub mod recorder;
pub mod registro_ficheiros;
pub mod relatorio;
pub mod resolver;
pub mod ring;
pub mod schedule;
pub mod sequencial;
pub mod track;

pub use agendador::{dias_desde_epoca, minutos_agenda, minutos_dia_de_iso};
pub use audio::{epoch_de_iso8601, iso8601_de_epoch, AudioSink, Clock, RelogioSistema};
pub use codigos::{
    validar_codigo, CodigoPersonalizado, ModoResolucao, RegistroCodigos, TipoCodigo,
    CODIGOS_RESERVADOS, TAMANHO_MAXIMO_CODIGO,
};
pub use cue::{aviso_pre_escuta, ConfigPreEscuta, EstadoPreEscuta, PreEscuta};
pub use decode::{decode_file, precisa_fallback_externo, DecodeError, DecodedAudio};
pub use ecad::{to_exp_line, validate_ecad_record, EcadRecord};
pub use engine::{
    tipo_nome, Decodificador, DecodificadorSymphonia, EngineConfig, EstadoMotor, ItemResolvido,
    PlayoutEngine, RegrasMistura, ResumoItem,
};
pub use etiquetas::{ler_etiquetas, EtiquetasAudio};
pub use map_parser::{
    format_grade, format_map, map_to_json, parse_grade, parse_grade_blocks,
    parse_grade_com_registro, parse_map, parse_map_com_registro, ComentarioMapa, Grade, GradeBlock,
    GradeMeta, GradeRule, MapEntry, MapFile, MapItem, MapItemKind, ModoBloco, ParseError,
};
pub use play_log::{PlayLog, PlayLogEntry};
pub use queue::{PlayQueue, QueueItem, QueueItemKind, QueueOrigin};
pub use recorder::{nome_ficheiro_gravacao, ConfigGravacao, Gravador, SegmentoGravacao};
pub use registro_ficheiros::{
    chave_codigo, mesmo_caminho, validar_codigo_arquivo, FicheiroRegistado, RegistroFicheiros,
    TipoFicheiro, FUSO_EMISSORA_MIN, NOME_FICHEIRO_REGISTO,
};
pub use relatorio::{
    relatorio_auditoria, relatorio_auditoria_csv, relatorio_ecad_csv, relatorio_musicas,
    relatorio_spots, LinhaAuditoria, LinhaMusica, LinhaSpot,
};
pub use resolver::{
    casa_com_prefixo, e_audio, FileStore, FsFileStore, Pastas, Resolucao, Resolver,
};
pub use ring::RingBuffer;
pub use schedule::{Block, BlockMode, Schedule};
pub use track::{compute_md5, compute_sha256, hash_file, CuePoints, Track};
