//! Testes da pausa manual na fila (`QueueItemKind::Pausa`, item 2 do
//! feedback v0.1.0): o motor segura o ar sem áudio até o operador
//! pular — só o Pular retoma a programação. Sem hardware de áudio:
//! descodificador e relógio falsos, como em `engine_tests.rs`.

use radio_core::{
    tipo_nome, Clock, DecodeError, DecodedAudio, Decodificador, EngineConfig, PlayoutEngine,
    QueueItemKind, QueueOrigin,
};
use std::path::{Path, PathBuf};

/// Relógio falso: hora de parede fixa.
struct RelogioFalso;

impl Clock for RelogioFalso {
    fn monotonic_millis(&self) -> u64 {
        0
    }

    fn wall_clock_iso8601(&self) -> String {
        "2026-12-08T06:00:00-03:00".to_string()
    }
}

/// Descodificador falso: 2 s de PCM por ficheiro; ficheiros com
/// "falha" no nome devolvem erro.
struct DecodificadorFalso;

impl Decodificador for DecodificadorFalso {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        if caminho.to_string_lossy().contains("falha") {
            return Err(DecodeError::Corrompido(
                "ficheiro de teste avariado".to_string(),
            ));
        }
        let taxa = 44100u32;
        let frames = (2000usize * taxa as usize) / 1000;
        Ok(DecodedAudio {
            samples: vec![0.5f32; frames * 2],
            sample_rate: taxa,
            channels: 2,
        })
    }
}

fn motor_teste() -> PlayoutEngine {
    PlayoutEngine::novo(
        EngineConfig {
            silencio_limite_ms: 3000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(RelogioFalso),
    )
}

fn musica(motor: &mut PlayoutEngine, titulo: &str) {
    motor.adicionar_manual(
        QueueItemKind::Musica,
        titulo.to_string(),
        Some(PathBuf::from(format!("/radio/{titulo}.wav"))),
        QueueOrigin::Manual,
    );
}

/// Renderiza `segundos` segundos de áudio (44100 frames = 1 s).
fn renderizar_segundos(motor: &mut PlayoutEngine, segundos: usize) {
    for _ in 0..segundos {
        let saida = motor.renderizar(44100);
        assert_eq!(saida.len(), 44100 * 2);
    }
}

#[test]
fn tipo_nome_pausa() {
    assert_eq!(tipo_nome(QueueItemKind::Pausa), "pausa");
}

#[test]
fn pausa_segura_o_ar_ate_ser_pulada() {
    let mut motor = motor_teste();
    musica(&mut motor, "Música 1");
    motor.inserir_pausa();
    musica(&mut motor, "Música 2");
    motor.tocar();
    // A primeira música (2 s) toca até ao fim…
    renderizar_segundos(&mut motor, 2);
    // …e o ar fica seguro na pausa: sem áudio, sem avançar.
    let estado = motor.estado();
    assert!(estado.pausa_manual, "a pausa tem de segurar o ar");
    assert_eq!(
        estado.atual.as_ref().map(|a| a.tipo.as_str()),
        Some("pausa")
    );
    assert_eq!(
        estado.atual.as_ref().map(|a| a.titulo.as_str()),
        Some("Pausa manual")
    );
    assert_eq!(estado.fila.len(), 1, "a música a seguir fica na fila");
    assert_eq!(estado.fila[0].titulo, "Música 2");
    // Renderizar 5 s em pausa: continua segura, sem emergência.
    renderizar_segundos(&mut motor, 5);
    let estado = motor.estado();
    assert!(estado.pausa_manual);
    assert_eq!(estado.silencio_ms, 0, "o silêncio da pausa não conta");
    assert!(!estado.emergencia_ativa);
    // Só o Pular retoma a programação.
    motor.pular();
    let estado = motor.estado();
    assert!(!estado.pausa_manual);
    assert_eq!(
        estado.atual.as_ref().map(|a| a.tipo.as_str()),
        Some("musica")
    );
    assert_eq!(
        estado.atual.as_ref().map(|a| a.titulo.as_str()),
        Some("Música 2")
    );
    // O log regista a pausa pulada (sem veiculação).
    let pausa_no_log = motor.log().entries.iter().any(|e| {
        e.item_type == "pausa"
            && e.cut_reason.as_deref() == Some("pausa manual pulada pelo operador")
    });
    assert!(pausa_no_log, "a pausa pulada tem de ficar no log");
}

#[test]
fn tocar_nao_fura_a_pausa() {
    let mut motor = motor_teste();
    motor.inserir_pausa();
    motor.tocar();
    renderizar_segundos(&mut motor, 1);
    assert!(motor.em_pausa_manual());
    // Tocar outra vez não fura a pausa.
    motor.tocar();
    renderizar_segundos(&mut motor, 2);
    assert!(motor.em_pausa_manual(), "o Tocar não pode furar a pausa");
    assert!(motor.estado().fila.is_empty());
}

#[test]
fn parar_desfaz_a_pausa() {
    let mut motor = motor_teste();
    motor.inserir_pausa();
    motor.tocar();
    renderizar_segundos(&mut motor, 1);
    assert!(motor.em_pausa_manual());
    motor.parar();
    assert!(!motor.em_pausa_manual());
    assert!(!motor.estado().tocando);
    assert!(motor.estado().fila.is_empty());
}

#[test]
fn pausa_no_fim_segura_sem_emergencia() {
    let mut motor = motor_teste();
    musica(&mut motor, "Música 1");
    motor.inserir_pausa();
    motor.tocar();
    renderizar_segundos(&mut motor, 2);
    assert!(motor.em_pausa_manual());
    // 5 s de pausa: sem emergência, apesar do limite de 3 s.
    renderizar_segundos(&mut motor, 5);
    let estado = motor.estado();
    assert!(estado.pausa_manual);
    assert!(!estado.emergencia_ativa);
    assert_eq!(estado.silencio_ms, 0);
}

#[test]
fn inserir_pausa_em_posicao() {
    let mut motor = motor_teste();
    musica(&mut motor, "Música 1");
    musica(&mut motor, "Música 2");
    motor.inserir_pausa_em(1);
    let estado = motor.estado();
    assert_eq!(estado.fila.len(), 3);
    assert_eq!(estado.fila[0].titulo, "Música 1");
    assert_eq!(estado.fila[1].tipo, "pausa");
    assert_eq!(estado.fila[2].titulo, "Música 2");
}

#[test]
fn pausa_pode_ser_movida_e_removida_na_fila() {
    let mut motor = motor_teste();
    musica(&mut motor, "Música 1");
    motor.inserir_pausa();
    musica(&mut motor, "Música 2");
    assert!(motor.mover_na_fila(1, 0), "a pausa move-se na fila");
    assert_eq!(motor.estado().fila[0].tipo, "pausa");
    let removida = motor.remover_da_fila(0).expect("remover a pausa");
    assert_eq!(removida.queue_item.kind, QueueItemKind::Pausa);
    assert_eq!(motor.tamanho_fila(), 2);
}

#[test]
fn pausa_nao_entra_em_crossfade_com_a_anterior() {
    // A música a seguir à pausa não pode soar durante a anterior:
    // a pausa é um corte limpo (o pré-carregamento pára nela).
    let mut motor = motor_teste();
    musica(&mut motor, "Música 1");
    motor.inserir_pausa();
    musica(&mut motor, "Música 2");
    motor.tocar();
    // Renderizar a primeira música inteira e ver o que saiu: nos
    // últimos 2 s (janela de crossfade música→música) o sinal tem
    // de ser só a Música 1 (amplitude 0.5); se a Música 2 entrasse
    // em crossfade, a soma passaria de 0.5.
    let mut maximo_janela = 0.0f32;
    for _ in 0..2 {
        let saida = motor.renderizar(44100);
        for amostra in saida.iter().skip(44100) {
            maximo_janela = maximo_janela.max(amostra.abs());
        }
    }
    assert!(
        maximo_janela <= 0.5001,
        "a música a seguir à pausa não pode entrar em crossfade (máx. {maximo_janela})"
    );
    assert!(motor.em_pausa_manual());
}

#[test]
fn inserir_pausa_no_fim() {
    let mut motor = motor_teste();
    motor.inserir_pausa();
    motor.inserir_pausa();
    assert_eq!(motor.tamanho_fila(), 2);
    assert!(motor.estado().fila.iter().all(|i| i.tipo == "pausa"));
}
