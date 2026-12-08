//! Testes do motor de playout (`radio-core/src/engine.rs`).
//!
//! Sem hardware de áudio: o motor é alimentado por um descodificador
//! falso (gera PCM sintético) e por um relógio falso. O que se testa
//! aqui é a lógica — ordem da fila, salto de ficheiro em falta,
//! emergência por silêncio, crossfade, log — e não a placa de som.

use radio_core::{
    tipo_nome, DecodeError, DecodedAudio, Decodificador, EngineConfig, PlayoutEngine,
    RegistroCodigos, RelogioSistema,
};
use radio_core::{Clock, PlayLog};
use radio_core::{Pastas, Resolver};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Relógio falso: hora de parede fixa, monotónico a avançar 1 ms por
/// chamada (suficiente para os testes do motor).
struct RelogioFalso {
    fixo: Mutex<u64>,
}

impl RelogioFalso {
    fn novo() -> Self {
        Self {
            fixo: Mutex::new(0),
        }
    }
}

impl Clock for RelogioFalso {
    fn monotonic_millis(&self) -> u64 {
        let mut v = self.fixo.lock().unwrap();
        *v += 1;
        *v
    }

    fn wall_clock_iso8601(&self) -> String {
        "2026-12-08T06:00:00-03:00".to_string()
    }
}

/// Descodificador falso: gera PCM sintético por ficheiro.
///
/// A amplitude depende do nome do ficheiro (para o teste de
/// crossfade distinguir as duas faixas); ficheiros com "falha" no
/// nome devolvem erro (para o teste de salto).
struct DecodificadorFalso;

impl Decodificador for DecodificadorFalso {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        let nome = caminho.to_string_lossy().into_owned();
        if nome.contains("falha") {
            return Err(DecodeError::Corrompido(
                "ficheiro de teste avariado".to_string(),
            ));
        }
        let amplitude = if nome.contains("0055") || nome.contains("spot") {
            -0.5f32
        } else {
            0.5f32
        };
        let duracao_ms = 2000u64;
        let taxa = 44100u32;
        let frames = (duracao_ms as usize * taxa as usize) / 1000;
        Ok(DecodedAudio {
            samples: vec![amplitude; frames * 2],
            sample_rate: taxa,
            channels: 2,
        })
    }
}

/// `FileStore` em memória para os testes do resolvedor.
struct FicheirosFalsos {
    pastas: HashMap<PathBuf, Vec<String>>,
}

impl radio_core::FileStore for FicheirosFalsos {
    fn listar(&self, pasta: &Path) -> Vec<String> {
        let mut v = self.pastas.get(pasta).cloned().unwrap_or_default();
        v.sort();
        v
    }

    fn existe(&self, caminho: &Path) -> bool {
        let pasta = caminho.parent().unwrap_or(Path::new(""));
        let nome = caminho.file_name().unwrap_or_default().to_string_lossy();
        self.pastas
            .get(pasta)
            .map(|v| v.iter().any(|n| n == &nome))
            .unwrap_or(false)
    }
}

fn radio_teste() -> (Pastas, FicheirosFalsos) {
    let base = PathBuf::from("/radio");
    let pastas = Pastas::nova(&base);
    let mut mapa: HashMap<PathBuf, Vec<String>> = HashMap::new();
    mapa.insert(
        base.join("Vinhetas"),
        vec!["vinheta-a.wav".into(), "vinheta-b.wav".into()],
    );
    mapa.insert(
        base.join("Comerciais"),
        vec!["0055 - Cliente X.wav".into(), "0023 - Cliente Y.wav".into()],
    );
    mapa.insert(
        base.join("HoraCerta"),
        vec!["0600.wav".into(), "0615.wav".into()],
    );
    mapa.insert(base.join("Temperatura"), vec!["temp.wav".into()]);
    mapa.insert(base.join("Emergencia"), vec!["emergencia.wav".into()]);
    mapa.insert(base.join("Textos"), vec!["02.txt".into()]);
    (pastas, FicheirosFalsos { pastas: mapa })
}

fn motor_teste(silencio_limite_ms: u64) -> PlayoutEngine {
    PlayoutEngine::novo(
        EngineConfig {
            silencio_limite_ms,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(RelogioFalso::novo()),
    )
}

/// Renderiza o motor até ele ficar sem nada para tocar (ou até ao
/// limite de iterações), em blocos de 100 ms.
fn renderizar_ate_fim(motor: &mut PlayoutEngine) {
    for _ in 0..2000 {
        let estado = motor.estado();
        if !estado.tocando && estado.atual.is_none() {
            break;
        }
        motor.renderizar(4410); // 100 ms a 44100 Hz
        let estado = motor.estado();
        if estado.atual.is_none() && estado.fila.is_empty() && !estado.emergencia_ativa {
            break;
        }
    }
}

#[test]
fn ordem_da_fila_a_partir_do_mapa() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let mapa = "06:00 VH, 55, VHC, HC\n";
    let erros = motor.carregar_mapa(mapa, &registro, &mut resolver);
    assert!(
        erros.is_empty(),
        "mapa válido não devia dar erros: {erros:?}"
    );
    assert_eq!(motor.tamanho_fila(), 4);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let log = motor.log();
    let tocados: Vec<&str> = log
        .entries
        .iter()
        .filter(|e| e.aired)
        .map(|e| e.item_type.as_str())
        .collect();
    assert_eq!(
        tocados,
        vec!["vinheta", "comercial", "vinheta_hora", "hora_certa"],
        "a ordem do mapa tem de ser a ordem do ar; log: {:?}",
        log.entries
    );
    assert!(log.entries.iter().all(|e| e.operator == "operador-teste"));
}

#[test]
fn ficheiro_em_falta_e_saltado_sem_parar_o_ar() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    // 99 não tem ficheiro; 55 tem.
    let erros = motor.carregar_mapa("06:00 99, 55\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    assert_eq!(motor.tamanho_fila(), 1, "só o 55 entra na fila");
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let saltados: Vec<_> = motor.log().entries.iter().filter(|e| !e.aired).collect();
    assert_eq!(saltados.len(), 1);
    assert_eq!(saltados[0].track_code.as_deref(), Some("99"));
    assert!(saltados[0]
        .cut_reason
        .as_deref()
        .unwrap_or("")
        .contains("ficheiro em falta"));
    // O 55 tocou na mesma.
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.aired && e.track_code.as_deref() == Some("55")));
}

#[test]
fn silencio_dispara_a_emergencia_e_regista_alerta() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(500); // limite curto, para o teste
    motor.definir_emergencia(resolver.ficheiros_emergencia());
    let _ = registro;
    // Fila vazia: só silêncio.
    motor.tocar();
    // Renderizar 500 ms de silêncio (a fila está vazia) — o limite é 500 ms.
    for _ in 0..5 {
        let saida = motor.renderizar(4410);
        assert!(saida.iter().all(|s| *s == 0.0));
    }
    let estado = motor.estado();
    assert!(estado.emergencia_ativa, "a emergência devia estar ativa");
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.item_type == "alerta_silencio"));
    // O item de emergência está no ar (amplitude 0.5 do descodificador falso).
    let saida = motor.renderizar(441);
    assert!(saida.iter().any(|s| *s != 0.0), "a emergência tem de soar");
}

#[test]
fn pular_regista_corte_e_avanca() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    motor.renderizar(4410);
    motor.pular();
    let cortados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.cut_reason.as_deref() == Some("cortado pelo operador"))
        .collect();
    assert_eq!(cortados.len(), 1);
    assert_eq!(cortados[0].item_type, "vinheta");
    renderizar_ate_fim(&mut motor);
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.aired && e.item_type == "comercial"));
}

#[test]
fn texto_ao_vivo_e_registado_sem_audio() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 TEXTO:02, 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let texto = motor
        .log()
        .entries
        .iter()
        .find(|e| e.item_type == "texto")
        .expect("o texto tem de estar no log");
    assert!(texto.aired);
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.aired && e.item_type == "comercial"));
}

#[test]
fn crossfade_mistura_o_proximo_item() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(RelogioFalso::novo()),
    );
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    // A vinheta tem 2000 ms; o crossfade começa aos 1000 ms.
    // Renderizar 1500 ms: os últimos 500 ms têm de misturar a
    // vinheta (0.5) com o spot (-0.5) — a amplitude tem de estar
    // entre -0.5 e 0.5 e a variar (não constante).
    let mut amostras: Vec<f32> = Vec::new();
    for _ in 0..15 {
        amostras.extend(motor.renderizar(4410));
    }
    let fim = &amostras[amostras.len() - 4410 * 2..];
    let tem_mistura = fim.iter().any(|s| *s != 0.5 && *s != -0.5 && *s != 0.0);
    assert!(
        tem_mistura,
        "no crossfade a amostra tem de ser a mistura das duas"
    );
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired)
        .map(|e| e.item_type.as_str())
        .collect();
    assert_eq!(tocados, vec!["vinheta", "comercial"]);
}

#[test]
fn precarregar_proximo_salva_decode_e_deixa_a_fila_pronta() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    motor.precarregar_proximo();
    let estado = motor.estado();
    assert!(
        estado.proximo.is_some(),
        "o próximo devia estar pré-carregado"
    );
    assert_eq!(estado.proximo.as_ref().unwrap().tipo, "comercial");
}

#[test]
fn relogio_sistema_iso8601_2026_12_08() {
    // 2026-12-08T06:00:00Z = 1796709600; em -03:00 são 03:00.
    let iso = radio_core::iso8601_de_epoch(1_796_709_600, -180);
    assert_eq!(iso, "2026-12-08T03:00:00-03:00");
    let _ = RelogioSistema::novo();
    let _ = PlayLog::new();
    let _ = tipo_nome(radio_core::QueueItemKind::Musica);
}

// ── Novidades da UI (Spaces/botoneira + fila) ────────────────────────

fn fila_teste(motor: &mut PlayoutEngine) {
    use radio_core::{QueueItemKind, QueueOrigin};
    for titulo in ["um", "dois", "tres"] {
        motor.adicionar_manual(
            QueueItemKind::Musica,
            titulo.to_string(),
            Some(PathBuf::from(format!("/radio/{titulo}.wav"))),
            QueueOrigin::Programado,
        );
    }
}

#[test]
fn mover_na_fila_reordena_e_rejeita_indices_invalidos() {
    let mut motor = motor_teste(3000);
    fila_teste(&mut motor);
    assert!(motor.mover_na_fila(0, 2));
    let estado = motor.estado();
    let titulos: Vec<&str> = estado.fila.iter().map(|i| i.titulo.as_str()).collect();
    assert_eq!(titulos, vec!["dois", "tres", "um"]);
    assert!(!motor.mover_na_fila(0, 0), "mesmo índice não move");
    assert!(!motor.mover_na_fila(0, 9), "fora da fila não move");
    assert!(!motor.mover_na_fila(9, 0), "fora da fila não move");
}

#[test]
fn ganho_por_item_afeta_a_amplitude_renderizada() {
    use radio_core::{QueueItemKind, QueueOrigin};
    let mut motor = motor_teste(3000);
    motor.adicionar_urgente_com_opcoes(
        QueueItemKind::Musica,
        "metade".to_string(),
        Some(PathBuf::from("/radio/metade.wav")),
        QueueOrigin::Manual,
        0.5,
        false,
    );
    motor.tocar();
    let saida = motor.renderizar(4410); // 100 ms; descodificador falso: ±0.5
    let maximo = saida.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        (maximo - 0.25).abs() < 0.001,
        "ganho 0.5 sobre amplitude 0.5 devia dar 0.25, deu {maximo}"
    );
}

#[test]
fn item_em_loop_repete_em_vez_de_avancar() {
    use radio_core::{QueueItemKind, QueueOrigin};
    let mut motor = motor_teste(3000);
    motor.adicionar_urgente_com_opcoes(
        QueueItemKind::Trilha,
        "trilha-loop".to_string(),
        Some(PathBuf::from("/radio/trilha.wav")),
        QueueOrigin::Manual,
        1.0,
        true,
    );
    motor.tocar();
    // O item dura 2 s no descodificador falso; renderizar 3 s.
    for _ in 0..30 {
        motor.renderizar(4410);
    }
    let estado = motor.estado();
    assert!(
        estado.atual.is_some(),
        "em loop, o item devia continuar no ar depois de 3 s"
    );
    assert_eq!(estado.atual.as_ref().unwrap().titulo, "trilha-loop");
    // Desligar o loop e deixar terminar: o item acaba e o ar fica vazio.
    assert!(motor.definir_repetir_atual(false));
    for _ in 0..30 {
        motor.renderizar(4410);
    }
    assert!(
        motor.estado().atual.is_none(),
        "sem loop, o item devia acabar"
    );
}
