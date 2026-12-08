//! Adaptadores de plataforma — **ESQUELETO**.
//!
//! O motor de áudio completo (decode, ring buffer, crossfade) é o
//! Prompt 2 do roteiro (guia §8.4). Este ficheiro define apenas os dois
//! `trait`s pelos quais o `core` fala com a plataforma — sem importar
//! `cpal`, `symphonia` ou qualquer API de sistema operativo — para que o
//! resto do `core` (parser, fila, log) já possa ser construído e testado
//! sem hardware de áudio.
//!
//! A implementação real (Prompt 2) usa `cpal` (WASAPI no Windows,
//! ALSA/PulseAudio/PipeWire no Linux) e `symphonia` para decode, com
//! fallback para FFmpeg/`libopus` no Opus e no WMA (guia §11.2).
//!
//! # A regra do callback de áudio (guia §3.2 e AGENTS.md §3)
//!
//! > **O callback de áudio nunca aloca, nunca faz lock, nunca lê
//! > ficheiros — só drena um ring buffer.**
//!
//! A descodificação corre noutra thread e pré-carrega o início da próxima
//! faixa (gapless). Qualquer `println!`, leitura de ficheiro ou `Mutex`
//! dentro do callback é um erro de design — rever o diff do motor antes
//! de aceitar. **Nunca inventar uma API de `cpal`/`symphonia`:** confirmar
//! na documentação oficial (docs.rs) antes de usar.

/// Saída de áudio da plataforma.
///
/// **Esqueleto** — a implementação real chega com o motor de playout
/// (Prompt 2). Permite escolher o dispositivo por tipo (música,
/// comercial, CUE, trilha) na camada da aplicação.
pub trait AudioSink {
    /// Taxa de amostragem do dispositivo, em Hz (ex.: 44100).
    fn sample_rate(&self) -> u32;
    /// Número de canais (1 = mono, 2 = estéreo).
    fn channels(&self) -> u16;
    /// Escreve amostras intercaladas (`f32`, -1.0 a 1.0) no dispositivo.
    ///
    /// Devolve o número de amostras aceites. Chamado apenas pelo motor,
    /// fora do callback de áudio — o callback só drena o ring buffer.
    fn write_frames(&mut self, frames: &[f32]) -> usize;
}

/// Relógio da plataforma.
///
/// Separa os dois tempos que o playout precisa (guia §4.3):
///
/// - **Monotónico** ([`Clock::monotonic_millis`]) — comanda a fila e o
///   detector de silêncio. Nunca anda para trás nem salta com acertos de
///   hora.
/// - **De parede** ([`Clock::wall_clock_iso8601`]) — só para exibir a
///   hora e para os blocos `FIXO`. A deriva corrige-se ao carregar a
///   grade do dia.
pub trait Clock {
    /// Tempo monotónico em milissegundos (não se usa para exibir horas).
    fn monotonic_millis(&self) -> u64;
    /// Hora de parede em ISO 8601 com fuso horário
    /// (ex.: `"2026-12-08T06:00:00-03:00"`).
    fn wall_clock_iso8601(&self) -> String;
}
