//! Adaptadores de plataforma.
//!
//! O `core` é Rust puro e nunca importa `cpal`, `symphonia` ou
//! qualquer API de sistema operativo — fala com a plataforma só
//! através dos `trait`s deste ficheiro. A implementação real vive na
//! camada da aplicação (Play It! / Record It!):
//!
//! - [`AudioSink`]: saída de áudio (cpal — WASAPI no Windows,
//!   ALSA/PulseAudio/PipeWire no Linux).
//! - [`Clock`]: relógio monotónico (fila, detector de silêncio) e de
//!   parede (exibir a hora, blocos `FIXO`).
//! - [`RelogioSistema`]: implementação de [`Clock`] com `std::time`,
//!   usada pela aplicação e pelos testes.
//!
//! # A regra do callback de áudio (guia §3.2 e AGENTS.md §3)
//!
//! > **O callback de áudio nunca aloca, nunca faz lock, nunca lê
//! > ficheiros — só drena um ring buffer.**
//!
//! A descodificação corre noutra thread e pré-carrega o início da
//! próxima faixa (gapless). Qualquer `println!`, leitura de ficheiro
//! ou `Mutex` dentro do callback é um erro de design — rever o diff
//! do motor antes de aceitar. **Nunca inventar uma API de
//! `cpal`/`symphonia`:** confirmar na documentação oficial (docs.rs)
//! antes de usar.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Saída de áudio da plataforma.
///
/// Permite escolher o dispositivo por tipo (música, comercial, CUE,
/// trilha) na camada da aplicação.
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
///
/// O relógio é `Send` pelo mesmo motivo que o descodificador: o
/// motor atravessa threads na camada Tauri.
pub trait Clock: Send {
    /// Tempo monotónico em milissegundos (não se usa para exibir horas).
    fn monotonic_millis(&self) -> u64;
    /// Hora de parede em ISO 8601 com fuso horário
    /// (ex.: `"2026-12-08T06:00:00-03:00"`).
    fn wall_clock_iso8601(&self) -> String;
}

/// Relógio do sistema (`std::time`), para a aplicação e para os testes.
///
/// O fuso horário por omissão é o da emissora (-03:00); a aplicação
/// pode passar outro deslocamento com
/// [`RelogioSistema::com_deslocamento`].
#[derive(Debug, Clone)]
pub struct RelogioSistema {
    inicio: Instant,
    /// Deslocamento do fuso horário em minutos (ex.: -180 = -03:00).
    deslocamento_minutos: i32,
}

impl RelogioSistema {
    /// Relógio do sistema com o fuso da emissora (-03:00).
    pub fn novo() -> Self {
        Self {
            inicio: Instant::now(),
            deslocamento_minutos: -180,
        }
    }

    /// Relógio do sistema com outro deslocamento de fuso horário
    /// (minutos, ex.: `-180` para -03:00, `0` para UTC).
    pub fn com_deslocamento(deslocamento_minutos: i32) -> Self {
        Self {
            inicio: Instant::now(),
            deslocamento_minutos,
        }
    }
}

impl Default for RelogioSistema {
    fn default() -> Self {
        Self::novo()
    }
}

impl Clock for RelogioSistema {
    fn monotonic_millis(&self) -> u64 {
        self.inicio.elapsed().as_millis() as u64
    }

    fn wall_clock_iso8601(&self) -> String {
        let agora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        iso8601_de_epoch(agora, self.deslocamento_minutos)
    }
}

/// Converte segundos desde a época Unix em ISO 8601 com o
/// deslocamento de fuso dado (minutos). Algoritmo civil-a-partir-de-dias
/// (Howard Hinnant), sem dependência de crate de datas.
pub fn iso8601_de_epoch(segundos_utc: u64, deslocamento_minutos: i32) -> String {
    let segundos = segundos_utc as i64 + deslocamento_minutos as i64 * 60;
    let dias = segundos.div_euclid(86_400);
    let resto = segundos.rem_euclid(86_400);
    let hora = (resto / 3600) as u32;
    let minuto = ((resto % 3600) / 60) as u32;
    let segundo = (resto % 60) as u32;

    let z = dias + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let dia = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let mes = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let ano = if mes <= 2 { y + 1 } else { y };
    let sinal = if deslocamento_minutos < 0 { '-' } else { '+' };
    let abs = deslocamento_minutos.abs();
    format!(
        "{ano:04}-{mes:02}-{dia:02}T{hora:02}:{minuto:02}:{segundo:02}{sinal}{:02}:{:02}",
        abs / 60,
        abs % 60
    )
}
