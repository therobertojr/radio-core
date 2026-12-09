//! Agendador por relógio (0.6 — AU-C5, AU-C6).
//!
//! A semântica decidida está na análise dos sistemas de referência §3
//! (decisões D2):
//!
//! - **FIXO** corta o item atual com fade-out no segundo exato e
//!   descarta o resto do bloco anterior; o item cortado fica no log
//!   com `cortado por bloco fixo`.
//! - **DESCARTE** espera o item atual terminar e descarta as
//!   inserções que ultrapassam o início do próximo bloco.
//! - **Bloco normal** atrasa sem recuperar horário: se a fila atrasar,
//!   o bloco começa atrasado e o atraso fica no log.
//! - **Mapa carregado fora de hora** salta os itens passados e
//!   regista-os como `não veiculado (hora passada)`.
//! - **Motor parado dispara sozinho** no próximo bloco (opção ligada
//!   por padrão).
//! - **Blocos noturnos 22:00–06:00** são travessias da meia-noite,
//!   com a madrugada do dia anterior.
//!
//! Este módulo só tem matemática de tempo — pura e testável sem motor:
//! o relógio de parede (ISO 8601) vira **minutos de agenda** (minutos
//! desde as 00:00 do dia da agenda, podendo passar de 1440 quando a
//! hora é da madrugada do dia seguinte). A máquina de estados vive no
//! motor ([`crate::engine::PlayoutEngine::verificar_agendador`]).

/// Extrai de um ISO 8601 (`"2026-12-08T06:00:00-03:00"`) a data, os
/// minutos desde as 00:00 e os segundos. Devolve `None` se o formato
/// não for reconhecível.
pub fn minutos_dia_de_iso(iso: &str) -> Option<(String, u16, u8)> {
    let (data, hora) = iso.split_once('T')?;
    if data.len() != 10 || data.as_bytes()[4] != b'-' || data.as_bytes()[7] != b'-' {
        return None;
    }
    let partes: Vec<&str> = hora.split(':').collect();
    if partes.len() < 2 {
        return None;
    }
    let hh: u16 = partes[0].parse().ok()?;
    let mm: u16 = partes[1].parse().ok()?;
    if hh > 23 || mm > 59 {
        return None;
    }
    let ss: u8 = partes
        .get(2)
        .and_then(|s| s.get(..2))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Some((data.to_string(), hh * 60 + mm, ss))
}

/// Dias desde a época Unix para uma data `AAAA-MM-DD` (algoritmo
/// civil-a-partir-de-dias, inverso do de `iso8601_de_epoch`).
/// Devolve `None` para datas inválidas.
pub fn dias_desde_epoca(data: &str) -> Option<i64> {
    let partes: Vec<&str> = data.split('-').collect();
    if partes.len() != 3 {
        return None;
    }
    let ano: i64 = partes[0].parse().ok()?;
    let mes: i64 = partes[1].parse().ok()?;
    let dia: i64 = partes[2].parse().ok()?;
    if !(1..=12).contains(&mes) || !(1..=31).contains(&dia) {
        return None;
    }
    let y = if mes <= 2 { ano - 1 } else { ano };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if mes > 2 { mes - 3 } else { mes + 9 };
    let doy = (153 * mp + 2) / 5 + dia - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Minutos de agenda do instante `iso_agora` face ao dia da agenda
/// (`data_agenda`, `AAAA-MM-DD`): minutos desde as 00:00 do dia da
/// agenda. A madrugada do dia seguinte conta para lá de 1440
/// (01:30 de D+1 com agenda de D = 1530); uma hora anterior ao dia da
/// agenda dá negativo. Devolve `None` se a data ou a hora não forem
/// reconhecíveis.
pub fn minutos_agenda(data_agenda: &str, iso_agora: &str) -> Option<i64> {
    let (data, minutos, _) = minutos_dia_de_iso(iso_agora)?;
    let diferenca_dias = dias_desde_epoca(&data)? - dias_desde_epoca(data_agenda)?;
    Some(diferenca_dias * 1440 + minutos as i64)
}
