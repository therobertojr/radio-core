//! Testes do motor de playout (`radio-core/src/engine.rs`).
//!
//! Sem hardware de áudio: o motor é alimentado por um descodificador
//! falso (gera PCM sintético) e por um relógio falso. O que se testa
//! aqui é a lógica — ordem da fila, salto de ficheiro em falta,
//! emergência por silêncio, crossfade, log — e não a placa de som.

use radio_core::{
    mesmo_caminho, tipo_nome, DecodeError, DecodedAudio, Decodificador, EngineConfig,
    EtiquetasAudio, FicheiroRegistado, ItemResolvido, PlayoutEngine, QueueItemKind, QueueOrigin,
    RegistroCodigos, RegistroFicheiros, RelogioSistema, ResumoItem, TipoFicheiro, Track,
};
use radio_core::{Clock, PlayLog};
use radio_core::{Pastas, Resolver};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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

/// Descodificador que conta as chamadas (H25): prova que a pré-carga
/// em duas fases não decodifica com o lock do motor retido — o
/// contador só mexe quando alguém decodifica de propósito.
struct DecodificadorContador {
    chamadas: Arc<AtomicUsize>,
}

impl DecodificadorContador {
    fn novo() -> (Self, Arc<AtomicUsize>) {
        let chamadas = Arc::new(AtomicUsize::new(0));
        (
            Self {
                chamadas: chamadas.clone(),
            },
            chamadas,
        )
    }
}

impl Decodificador for DecodificadorContador {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        DecodificadorFalso.decodificar(caminho)
    }
}

/// H25: começar um item NÃO decodifica o próximo sincronamente (o
/// decode do próximo, com o lock retido, bloqueava as polls de 1 Hz,
/// o Pular e o FIXO). A pré-carga em duas fases — preparar (sem
/// decode) → decode fora do lock → instalar — deixa o próximo pronto
/// e o crossfade/gapless intacto.
#[test]
fn iniciar_item_nao_decodifica_o_proximo_sincronamente() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(descodificador),
        Box::new(RelogioFalso::novo()),
    );
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    // Só o item actual foi decodificado.
    assert_eq!(chamadas.load(Ordering::SeqCst), 1);
    motor.renderizar(4410);
    assert_eq!(
        chamadas.load(Ordering::SeqCst),
        1,
        "renderizar não pode decodificar o próximo item"
    );
    // Primeira fase: preparar não decodifica.
    let proximo = motor
        .preparar_precarga()
        .expect("há um próximo para pré-carregar");
    assert_eq!(proximo.queue_item.title, "0055 - Cliente X");
    assert_eq!(chamadas.load(Ordering::SeqCst), 1);
    // Segunda fase: o decode acontece FORA do lock (aqui, directo no
    // descodificador falso) e só o buffer pronto entra no motor.
    let audio = DecodificadorFalso
        .decodificar(Path::new("/radio/Comerciais/0055 - Cliente X.wav"))
        .expect("o spot falso decodifica");
    assert!(motor.instalar_precarga(proximo, audio));
    assert_eq!(
        chamadas.load(Ordering::SeqCst),
        1,
        "a instalação não decodifica"
    );
    assert_eq!(
        motor.estado().proximo.as_ref().unwrap().tipo,
        "comercial",
        "o próximo tem de estar pré-carregado"
    );
    // Gapless preservado: o crossfade mistura as duas faixas.
    let mut amostras: Vec<f32> = Vec::new();
    for _ in 0..15 {
        amostras.extend(motor.renderizar(4410));
    }
    let fim = &amostras[amostras.len() - 4410 * 2..];
    assert!(
        fim.iter().any(|s| *s != 0.5 && *s != -0.5 && *s != 0.0),
        "no crossfade a amostra tem de ser a mistura das duas"
    );
}

/// H25: um buffer pré-carregado fora de data (a fila mudou enquanto o
/// decode corria fora do lock) é recusado — nunca entra no ar um
/// item que já saiu da fila.
#[test]
fn instalar_precarga_fora_de_data_e_rejeitada() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    let proximo = motor
        .preparar_precarga()
        .expect("há um próximo para pré-carregar");
    // O operador remove o item da fila antes de a pré-carga chegar.
    assert!(motor.remover_da_fila(0).is_some());
    let audio = DecodificadorFalso
        .decodificar(Path::new("/radio/Comerciais/0055 - Cliente X.wav"))
        .expect("o spot falso decodifica");
    assert!(
        !motor.instalar_precarga(proximo, audio),
        "o buffer fora de data não pode entrar no ar"
    );
    assert!(motor.estado().proximo.is_none());
}

/// H25: uma pré-carga cuja decodificação falhou fora do lock remove o
/// item da fila e regista o salto — o mesmo que a pré-carga síncrona
/// fazia — e a preparação seguinte já devolve o item a seguir.
#[test]
fn rejeitar_precarga_remove_o_item_e_regista_o_salto() {
    use radio_core::{QueueItemKind, QueueOrigin};
    let mut motor = motor_teste(3000);
    motor.adicionar_manual(
        QueueItemKind::Musica,
        "avariado".to_string(),
        Some(PathBuf::from("/radio/falha.wav")),
        QueueOrigin::Manual,
    );
    motor.adicionar_manual(
        QueueItemKind::Musica,
        "ok".to_string(),
        Some(PathBuf::from("/radio/ok.wav")),
        QueueOrigin::Manual,
    );
    let proximo = motor
        .preparar_precarga()
        .expect("há um próximo para pré-carregar");
    assert_eq!(proximo.queue_item.title, "avariado");
    assert!(motor.rejeitar_precarga(&proximo, "falha ao decodificar: ficheiro avariado"));
    assert_eq!(motor.tamanho_fila(), 1);
    assert!(motor.log().entries.iter().any(|e| !e.aired
        && e.cut_reason
            .as_deref()
            .is_some_and(|m| m.contains("falha ao decodificar"))));
    // A preparação seguinte devolve o item a seguir, não o rejeitado.
    let seguinte = motor
        .preparar_precarga()
        .expect("há outro item para pré-carregar");
    assert_eq!(seguinte.queue_item.title, "ok");
}

/// D2-N1 (residual do H25, 2.ª ronda): `pular()` NÃO descarta a
/// pré-carga quando o item pré-carregado continua a ser o próximo
/// devido — o `avancar()` usa-o directamente, sem decodificar em
/// síncrono com o lock retido. O contador prova-o: com o 23 já
/// pré-carregado, o Pular não decodifica nada de novo e o 23 é o
/// item que entra no ar.
#[test]
fn pular_com_proximo_pre_carregado_nao_decodifica_em_sincrono() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(descodificador),
        Box::new(RelogioFalso::novo()),
    );
    motor.carregar_mapa("06:00 55, 23\n", &registro, &mut resolver);
    motor.tocar();
    assert_eq!(chamadas.load(Ordering::SeqCst), 1, "só o 55 decodificado");
    motor.precarregar_proximo();
    assert_eq!(chamadas.load(Ordering::SeqCst), 2, "o 23 pré-carregado");
    assert_eq!(
        motor.estado().proximo.as_ref().unwrap().titulo,
        "0023 - Cliente Y"
    );
    motor.pular();
    assert_eq!(
        chamadas.load(Ordering::SeqCst),
        2,
        "o Pular não pode decodificar o próximo em síncrono"
    );
    assert_eq!(
        motor.estado().atual.as_ref().unwrap().titulo,
        "0023 - Cliente Y",
        "o item pré-carregado é o que entra no ar"
    );
    assert!(
        motor.estado().proximo.is_none(),
        "a pré-carga foi consumida, não descartada"
    );
}

/// H12: o log de execução traz o artista (ID3 do cadastro) e o
#[test]
fn log_preenche_artista_e_sha_do_registo() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    // Registo central: o spot 55 com SHA.
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(
            FicheiroRegistado::novo(
                "/radio/Comerciais/0055 - Cliente X.wav",
                TipoFicheiro::Comercial,
                Some("55"),
                Some("sha-do-registo".to_string()),
                None,
                Some(2000),
                1_796_742_000,
                None,
                None,
            )
            .expect("registo de teste válido"),
        )
        .expect("adicionar registo de teste");
    motor.definir_registro_ficheiros(registros);
    // Cadastro de faixas: o mesmo spot, com artista (ID3) e outro SHA.
    let mut faixa = Track::new("id-55", "/radio/Comerciais/0055 - Cliente X.wav");
    faixa.code = Some("55".to_string());
    faixa.artist = Some("Cliente X".to_string());
    faixa.sha256 = Some("sha-do-cadastro".to_string());
    motor.definir_cadastro_faixas(vec![faixa]);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocado = motor
        .log()
        .entries
        .iter()
        .find(|e| e.aired && e.track_code.as_deref() == Some("55"))
        .expect("o 55 tocou");
    assert_eq!(tocado.artist_snapshot, "Cliente X");
    // O SHA do log vem do registo central (não do cadastro) — é a
    // fonte independente que permite a divergência disparar.
    assert_eq!(tocado.sha256_snapshot.as_deref(), Some("sha-do-registo"));
    // A vinheta, sem registo nem cadastro, continua com os campos vazios.
    let vinheta = motor
        .log()
        .entries
        .iter()
        .find(|e| e.item_type == "vinheta")
        .expect("a vinheta tocou");
    assert_eq!(vinheta.artist_snapshot, "");
    assert_eq!(vinheta.sha256_snapshot, None);
    // Fim a fim: o relatório de spots assinala a divergência quando o
    // cadastro tem outro SHA (o ficheiro mudou desde o cadastro).
    let mut faixa_cadastro = Track::new("id-55", "/radio/Comerciais/0055 - Cliente X.wav");
    faixa_cadastro.code = Some("55".to_string());
    faixa_cadastro.artist = Some("Cliente X".to_string());
    faixa_cadastro.sha256 = Some("sha-do-cadastro".to_string());
    let linhas = radio_core::relatorio_spots(motor.log(), &[faixa_cadastro]);
    assert_eq!(linhas.len(), 1);
    assert_eq!(
        linhas[0].sha256_quando_tocou.as_deref(),
        Some("sha-do-registo")
    );
    assert_eq!(
        linhas[0].divergencia.as_deref(),
        Some("ficheiro alterado desde o cadastro (SHA-256 diferente)")
    );
    // O CSV do log mantém o formato (cabeçalho igual, 11 colunas).
    let csv = motor.log_csv();
    assert!(csv.starts_with(PlayLog::cabecalho_csv()));
    assert!(csv.contains("Cliente X"), "o CSV tem de trazer o artista");
    assert!(csv.contains("sha-do-registo"), "o CSV tem de trazer o SHA");
}

/// H12 (fallback): sem registo central, o SHA do log cai para o do
/// cadastro — e o artista continua a vir da ID3 guardada.
#[test]
fn log_sha_cai_para_o_cadastro_sem_registo_central() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let mut faixa = Track::new("id-55", "/radio/Comerciais/0055 - Cliente X.wav");
    faixa.code = Some("55".to_string());
    faixa.artist = Some("Cliente X".to_string());
    faixa.sha256 = Some("sha-do-cadastro".to_string());
    motor.definir_cadastro_faixas(vec![faixa]);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocado = motor
        .log()
        .entries
        .iter()
        .find(|e| e.aired && e.track_code.as_deref() == Some("55"))
        .expect("o 55 tocou");
    assert_eq!(tocado.artist_snapshot, "Cliente X");
    assert_eq!(tocado.sha256_snapshot.as_deref(), Some("sha-do-cadastro"));
}

/// H12: um item saltado (ficheiro em falta) também traz o artista do
/// cadastro, pelo código — o log identifica o que devia ter ido ao ar.
/// H17: o salto só se regista quando o item chega ao ar sem ficheiro
/// (antes registava-se logo na carga); o marcador fica na fila até lá.
#[test]
fn log_de_item_saltado_traz_artista_do_cadastro_pelo_codigo() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let mut faixa = Track::new("id-99", "/radio/Comerciais/0099 - X.mp3");
    faixa.code = Some("99".to_string());
    faixa.artist = Some("Artista X".to_string());
    motor.definir_cadastro_faixas(vec![faixa]);
    motor.carregar_mapa("06:00 99, 55\n", &registro, &mut resolver);
    // O 99 fica na fila como marcador sem ficheiro (H17), não como
    // salto imediato — o log só o regista quando chega a vez dele.
    assert_eq!(motor.tamanho_fila(), 2);
    assert!(motor.log().entries.iter().all(|e| e.aired));
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let saltado = motor
        .log()
        .entries
        .iter()
        .find(|e| !e.aired && e.track_code.as_deref() == Some("99"))
        .expect("o 99 foi saltado");
    assert_eq!(saltado.artist_snapshot, "Artista X");
    assert_eq!(saltado.sha256_snapshot, None, "sem ficheiro, não há SHA");
}

/// H12 (metade artista): sem cadastro de faixas, o artista do log
/// vem do registo central — das etiquetas ID3 lidas no momento do
/// registo. É o caminho do Play It!, que não tem cadastro de faixas.
#[test]
fn log_artista_vem_do_registo_sem_cadastro() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let etiquetas = EtiquetasAudio {
        titulo: Some("Spot do Cliente X".to_string()),
        artista: Some("Artista do Registo".to_string()),
    };
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(
            FicheiroRegistado::novo(
                "/radio/Comerciais/0055 - Cliente X.wav",
                TipoFicheiro::Comercial,
                Some("55"),
                Some("sha-do-registo".to_string()),
                None,
                Some(2000),
                1_796_742_000,
                None,
                None,
            )
            .expect("registo de teste válido")
            .com_etiquetas(&etiquetas),
        )
        .expect("adicionar registo de teste");
    motor.definir_registro_ficheiros(registros);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocado = motor
        .log()
        .entries
        .iter()
        .find(|e| e.aired && e.track_code.as_deref() == Some("55"))
        .expect("o 55 tocou");
    assert_eq!(tocado.artist_snapshot, "Artista do Registo");
    assert_eq!(tocado.sha256_snapshot.as_deref(), Some("sha-do-registo"));
}

/// H12 (precedência): com artista no registo e no cadastro, o log
/// traz o do registo — os dois campos (artista e SHA) vêm da mesma
/// fonte, para a divergência se ler sempre contra o cadastro.
#[test]
fn log_artista_do_registo_ganha_ao_do_cadastro() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let etiquetas = EtiquetasAudio {
        titulo: Some("Spot do Cliente X".to_string()),
        artista: Some("Artista do Registo".to_string()),
    };
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(
            FicheiroRegistado::novo(
                "/radio/Comerciais/0055 - Cliente X.wav",
                TipoFicheiro::Comercial,
                Some("55"),
                Some("sha-do-registo".to_string()),
                None,
                Some(2000),
                1_796_742_000,
                None,
                None,
            )
            .expect("registo de teste válido")
            .com_etiquetas(&etiquetas),
        )
        .expect("adicionar registo de teste");
    motor.definir_registro_ficheiros(registros);
    let mut faixa = Track::new("id-55", "/radio/Comerciais/0055 - Cliente X.wav");
    faixa.code = Some("55".to_string());
    faixa.artist = Some("Artista do Cadastro".to_string());
    faixa.sha256 = Some("sha-do-cadastro".to_string());
    motor.definir_cadastro_faixas(vec![faixa]);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocado = motor
        .log()
        .entries
        .iter()
        .find(|e| e.aired && e.track_code.as_deref() == Some("55"))
        .expect("o 55 tocou");
    assert_eq!(tocado.artist_snapshot, "Artista do Registo");
}

/// Títulos da lista da UI, na ordem (`estado().fila`).
fn titulos_ui(fila: &[ResumoItem]) -> Vec<&str> {
    fila.iter().map(|i| i.titulo.as_str()).collect()
}

/// H4: fila com um item de hora futura à frente. O relógio falso
/// marca 06:00; o item das 07:00 ainda não está devido, por isso a
/// pré-carga escolhe o primeiro devido (B, índice cru 1) — e a
/// lista da UI é [A, C, D], sem o B. Cada teste parte de um motor
/// novo para não herdar a fila do anterior.
fn motor_h4() -> PlayoutEngine {
    let mut motor = motor_teste(3000);
    let mut futuro = ItemResolvido::manual(
        QueueItemKind::Musica,
        "Futuro 07:00".to_string(),
        Some(PathBuf::from("/radio/Musicas/futuro.mp3")),
        QueueOrigin::Manual,
        1.0,
        false,
    );
    futuro.inicio_previsto_min = Some(420); // 07:00
    futuro.hora_fixa = true;
    motor.inserir_item_em(0, futuro);
    for titulo in ["B devido", "C devido", "D devido"] {
        motor.adicionar_manual(
            QueueItemKind::Musica,
            titulo.to_string(),
            Some(PathBuf::from(format!("/radio/Musicas/{titulo}.mp3"))),
            QueueOrigin::Manual,
        );
    }
    motor.precarregar_proximo();
    let estado = motor.estado();
    assert_eq!(
        titulos_ui(&estado.fila),
        ["Futuro 07:00", "C devido", "D devido"],
        "a lista da UI exclui o pré-carregado (B)"
    );
    assert_eq!(
        estado.proximo.as_ref().map(|p| p.titulo.as_str()),
        Some("B devido")
    );
    motor
}

/// H4: remover o índice 1 da UI (o "C devido") com um item de hora
/// futura à frente remove o C — não o pré-carregado B, que é o
/// índice cru 1. Antes da correcção, o motor removia o B.
#[test]
fn h4_remover_indice_da_ui_com_hora_futura_atinge_o_item_certo() {
    let mut motor = motor_h4();
    let removido = motor.remover_da_fila(1).expect("o índice 1 da UI existe");
    assert_eq!(removido.queue_item.title, "C devido");
    assert_eq!(
        titulos_ui(&motor.estado().fila),
        ["Futuro 07:00", "D devido"]
    );
    // O pré-carregado (B) continua a ser o próximo — remover o C
    // não o tocou.
    assert_eq!(
        motor.estado().proximo.as_ref().map(|p| p.titulo.as_str()),
        Some("B devido")
    );
    // Fora da lista da UI: nada a remover.
    assert!(motor.remover_da_fila(2).is_none());
}

/// H4: mover na lista da UI com hora futura — o "D devido" (índice
/// 2 da UI, cru 3) vai para o índice 1 da UI, sem tocar no B.
#[test]
fn h4_mover_indice_da_ui_com_hora_futura_atinge_o_item_certo() {
    let mut motor = motor_h4();
    assert!(motor.mover_na_fila(2, 1));
    assert_eq!(
        titulos_ui(&motor.estado().fila),
        ["Futuro 07:00", "D devido", "C devido"]
    );
    assert_eq!(
        motor.estado().proximo.as_ref().map(|p| p.titulo.as_str()),
        Some("B devido"),
        "a pré-carga sobrevive ao movimento (não tocou na frente)"
    );
    assert!(motor.mover_na_fila(1, 2));
    assert_eq!(
        titulos_ui(&motor.estado().fila),
        ["Futuro 07:00", "C devido", "D devido"]
    );
    assert!(!motor.mover_na_fila(3, 0), "fora da lista da UI não move");
    assert!(!motor.mover_na_fila(0, 0), "mesmo índice não move");
}

/// H4: ganho e loop por índice da UI com hora futura — o volume e o
/// loop caem no "C devido" (índice 1 da UI), não no B (cru 1).
/// Lêem-se de volta ao remover o item (o resumo da UI não traz
/// ganho nem loop).
#[test]
fn h4_ganho_e_repetir_por_indice_da_ui_com_hora_futura() {
    let mut motor = motor_h4();
    assert!(motor.definir_ganho_na_fila(1, 0.5));
    assert!(motor.definir_repetir_na_fila(2, true));
    assert!(
        !motor.definir_ganho_na_fila(3, 0.5),
        "fora da lista não muda nada"
    );
    assert!(!motor.definir_repetir_na_fila(3, true));
    let c = motor.remover_da_fila(1).expect("o C continua na lista");
    assert_eq!(c.queue_item.title, "C devido");
    assert_eq!(c.ganho, 0.5);
    assert!(!c.repetir, "o loop foi para o D, não para o C");
    let d = motor.remover_da_fila(1).expect("o D passou a índice 1");
    assert_eq!(d.queue_item.title, "D devido");
    assert!(d.repetir);
}

/// H4: largar (inserir) na posição 1 da UI com hora futura insere
/// **depois** do pré-carregado B — a pausa fica entre o B e o C,
/// não entre o A e o B. Prova-se ao remover o A: a ordem passa a
/// ser [B, Pausa, C, D].
#[test]
fn h4_inserir_pausa_na_posicao_da_ui_com_hora_futura() {
    let mut motor = motor_h4();
    motor.inserir_pausa_em(1);
    assert_eq!(
        titulos_ui(&motor.estado().fila),
        ["Futuro 07:00", "Pausa manual", "C devido", "D devido"]
    );
    let a = motor.remover_da_fila(0).expect("o A continua na lista");
    assert_eq!(a.queue_item.title, "Futuro 07:00");
    assert_eq!(
        titulos_ui(&motor.estado().fila),
        ["B devido", "Pausa manual", "C devido", "D devido"],
        "a pausa entrou depois do pré-carregado B"
    );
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
    // 99 não tem ficheiro; 55 tem. H17: o 99 fica na fila como
    // marcador sem ficheiro (para re-resolver depois), não fora dela.
    let erros = motor.carregar_mapa("06:00 99, 55\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    assert_eq!(
        motor.tamanho_fila(),
        2,
        "o 99 é marcador, o 55 tem ficheiro"
    );
    assert!(
        motor
            .estado()
            .fila
            .iter()
            .any(|i| i.codigo.as_deref() == Some("99") && i.caminho.is_none()),
        "o marcador do 99 está na fila sem ficheiro"
    );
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

/// H17 (completo, 2.ª ronda): o spot registado DEPOIS da carga do
/// mapa entra no ar sem recarregar o mapa — o marcador sem ficheiro
/// é re-resolvido no lugar, mantendo a posição.
#[test]
fn spot_tardio_resolve_sem_recarregar_o_mapa() {
    let (pastas, mut ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 99, 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2, "o 99 é marcador na fila");
    assert!(
        motor
            .estado()
            .fila
            .iter()
            .any(|i| i.codigo.as_deref() == Some("99") && i.caminho.is_none()),
        "o marcador do 99 ainda não tem ficheiro"
    );
    // O spot é registado na redacção: o ficheiro aparece na pasta.
    drop(resolver);
    ficheiros
        .pastas
        .get_mut(&pastas.comerciais)
        .unwrap()
        .push("0099 - Cliente Z.wav".into());
    let mut resolver_fresco = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    assert_eq!(motor.resolver_itens_sem_ficheiro(&mut resolver_fresco), 1);
    // No lugar, com ficheiro — sem recarregar o mapa.
    let fila = motor.estado().fila;
    assert_eq!(fila.len(), 2);
    assert_eq!(fila[0].codigo.as_deref(), Some("99"));
    // Comparação por componentes (`mesmo_caminho`), não por string:
    // no Windows o motor devolve `\` (ou misto) e o literal é `/`.
    assert!(
        fila[0]
            .caminho
            .as_deref()
            .is_some_and(|c| mesmo_caminho(c, "/radio/Comerciais/0099 - Cliente Z.wav")),
        "o spot tardio resolveu para o ficheiro certo"
    );
    assert_eq!(fila[1].codigo.as_deref(), Some("55"));
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    assert!(
        motor.log().entries.iter().all(|e| e.aired),
        "os dois spots foram ao ar, sem saltos"
    );
}

/// H17: a re-resolução NUNCA mexe no item no ar nem no
/// pré-carregado — só nos marcadores sem ficheiro.
#[test]
fn resolver_itens_sem_ficheiro_nao_mexe_no_ar_nem_no_pre_carregado() {
    let (pastas, mut ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 55, 23, 99\n", &registro, &mut resolver);
    motor.tocar();
    motor.precarregar_proximo();
    assert_eq!(
        motor.estado().atual.as_ref().unwrap().titulo,
        "0055 - Cliente X"
    );
    assert_eq!(
        motor.estado().proximo.as_ref().unwrap().titulo,
        "0023 - Cliente Y"
    );
    drop(resolver);
    ficheiros
        .pastas
        .get_mut(&pastas.comerciais)
        .unwrap()
        .push("0099 - Cliente Z.wav".into());
    let mut resolver_fresco = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    assert_eq!(motor.resolver_itens_sem_ficheiro(&mut resolver_fresco), 1);
    assert_eq!(
        motor.estado().atual.as_ref().unwrap().titulo,
        "0055 - Cliente X",
        "o item no ar não muda"
    );
    assert_eq!(
        motor.estado().proximo.as_ref().unwrap().titulo,
        "0023 - Cliente Y",
        "o pré-carregado não muda"
    );
    assert_eq!(motor.tamanho_fila(), 2, "23 pré-carregado + 99 resolvido");
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired)
        .filter_map(|e| e.track_code.clone())
        .collect();
    assert_eq!(tocados, vec!["55", "23", "99"]);
}

/// H17: um texto ao vivo sem ficheiro também é marcador — e quando
/// resolve, volta a ser texto (não áudio): é registado como
/// executado na hora, sem tentar decodificar o `.txt`.
#[test]
fn texto_tardio_resolve_como_texto_e_nao_como_audio() {
    let (pastas, mut ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 TEXTO:09, 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2, "o texto é marcador na fila");
    drop(resolver);
    ficheiros
        .pastas
        .get_mut(&pastas.textos)
        .unwrap()
        .push("09.txt".into());
    let mut resolver_fresco = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    assert_eq!(motor.resolver_itens_sem_ficheiro(&mut resolver_fresco), 1);
    motor.tocar();
    motor.renderizar(4410); // 100 ms: o texto já devia estar no log
    let texto = motor
        .log()
        .entries
        .iter()
        .find(|e| e.track_code.as_deref() == Some("09"))
        .expect("o texto devia estar registado como executado");
    assert!(texto.aired, "o texto vai ao ar como texto, sem áudio");
}

/// H17: o código personalizado (`VHTV`) também se re-resolve — a
/// reconstrução do `MapItemKind` a partir do item da fila não pode
/// perder o código (a `VH` simples não tem código; uma vinheta COM
/// código só pode ser personalizada).
#[test]
fn codigo_personalizado_tardio_resolve_sem_recarregar_o_mapa() {
    use radio_core::codigos::{CodigoPersonalizado, ModoResolucao, TipoCodigo};
    let (pastas, mut ficheiros) = radio_teste();
    let mut registro = RegistroCodigos::padrao();
    registro
        .adicionar(
            CodigoPersonalizado::novo(
                "VHTV",
                "Vinhetas de verão",
                TipoCodigo::PastaSorteio,
                "Vinhetas/Verao",
                None,
                ModoResolucao::SorteioNaPasta,
            )
            .expect("código de teste válido"),
        )
        .expect("adicionar VHTV");
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.carregar_mapa("06:00 VHTV, 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2, "o VHTV é marcador na fila");
    drop(resolver);
    ficheiros.pastas.insert(
        pastas.base.join("Vinhetas/Verao"),
        vec!["verao-a.wav".into()],
    );
    let mut resolver_fresco = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    assert_eq!(motor.resolver_itens_sem_ficheiro(&mut resolver_fresco), 1);
    let fila = motor.estado().fila;
    assert_eq!(fila[0].codigo.as_deref(), Some("VHTV"));
    // Comparação por componentes (`mesmo_caminho`), não por string:
    // no Windows o motor devolve `\` (via `normalizar_lexical`) e o
    // literal é `/`.
    assert!(
        fila[0]
            .caminho
            .as_deref()
            .is_some_and(|c| mesmo_caminho(c, "/radio/Vinhetas/Verao/verao-a.wav")),
        "o código personalizado resolveu para o ficheiro certo"
    );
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
    // H25: a pré-carga já não é automática ao começar o item — a
    // aplicação conduz-na (aqui, explicitamente, pelo atalho síncrono).
    motor.precarregar_proximo();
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

/// P0-9: a hora certa resolvida por fallback (ficheiro do minuto
/// exacto em falta) regista o aviso "hora aproximada" nos avisos da
/// agenda — visível no No Ar — e NÃO no log de execução (o log é o
/// registo de auditoria do que foi ao ar).
#[test]
fn hora_certa_por_fallback_regista_aviso_hora_aproximada() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    // 06:05 não tem ficheiro exacto (só 0600 e 0615) — cai no
    // primeiro ficheiro da hora, com aviso.
    let erros = motor.carregar_mapa("06:05 HC\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    assert_eq!(motor.tamanho_fila(), 1);
    let avisos = motor.estado().avisos_agenda;
    assert_eq!(avisos.len(), 1, "um aviso de hora aproximada: {avisos:?}");
    assert!(
        avisos[0].contains("Hora aproximada"),
        "aviso: {:?}",
        avisos[0]
    );
    assert!(avisos[0].contains("0600.wav"), "aviso: {:?}", avisos[0]);
    assert!(
        motor.log().entries.is_empty(),
        "o aviso não é entrada do log de execução"
    );
}

/// P0-9: a hora certa com o ficheiro do minuto exacto não regista
/// aviso nenhum.
#[test]
fn hora_certa_exacta_nao_regista_aviso() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let erros = motor.carregar_mapa("06:00 HC\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    assert_eq!(motor.tamanho_fila(), 1);
    assert!(
        motor.estado().avisos_agenda.is_empty(),
        "resolução exacta não tem aviso"
    );
}

// ── O1-N1 (2.ª ronda): virada automática preserva itens manuais ─────

/// O1-N1: a limpeza da virada automática preserva os itens manuais e
/// as pausas manuais em espera, descarta só a programação do dia
/// anterior e regista o descarte com o motivo certo (nunca a culpar
/// o operador) + aviso visível na agenda.
#[test]
fn virada_automatica_preserva_manuais_e_pausas() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let erros = motor.carregar_mapa("06:00 VH, 55, VHC, HC\n", &registro, &mut resolver);
    assert!(erros.is_empty(), "mapa válido: {erros:?}");
    motor.adicionar_manual(
        QueueItemKind::Musica,
        "Dedicatória".to_string(),
        Some(PathBuf::from("/radio/Comerciais/0055 - Cliente X.wav")),
        QueueOrigin::Manual,
    );
    motor.adicionar_manual(
        QueueItemKind::Pausa,
        "Pausa manual".to_string(),
        None,
        QueueOrigin::Manual,
    );
    assert_eq!(motor.tamanho_fila(), 6);

    motor.limpar_fila_preservando_manuais();

    let estado = motor.estado();
    let fila: Vec<&str> = estado.fila.iter().map(|i| i.titulo.as_str()).collect();
    assert_eq!(
        fila,
        vec!["Dedicatória", "Pausa manual"],
        "só os itens manuais sobrevivem à virada"
    );
    let entradas = &motor.log().entries;
    assert_eq!(
        entradas.len(),
        4,
        "só os 4 itens programados vão para o log"
    );
    for entrada in entradas {
        assert_eq!(
            entrada.cut_reason.as_deref(),
            Some("removido na virada automática do dia"),
            "o descarte automático não pode culpar o operador: {entrada:?}"
        );
    }
    assert!(
        !entradas.iter().any(|e| e
            .cut_reason
            .as_deref()
            .is_some_and(|m| m.contains("pelo operador"))),
        "nenhum motivo pode dizer 'pelo operador' na virada automática"
    );
    let avisos = motor.estado().avisos_agenda;
    assert!(
        avisos
            .iter()
            .any(|a| a.contains("2 itens manuais preservados")),
        "a virada avisa o que preservou: {avisos:?}"
    );
}

/// O1-N1: a limpeza manual (`limpar_fila`) continua a registar o
/// motivo "pelo operador" — a distinção entre o caminho manual e o
/// automático é o que o teste acima protege.
#[test]
fn limpar_fila_manual_mantem_motivo_operador() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let erros = motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    assert_eq!(motor.tamanho_fila(), 2);

    motor.limpar_fila();

    assert_eq!(motor.tamanho_fila(), 0);
    let entradas = &motor.log().entries;
    assert_eq!(entradas.len(), 2);
    for entrada in entradas {
        assert_eq!(
            entrada.cut_reason.as_deref(),
            Some("excluído da fila pelo operador"),
            "a limpeza manual é do operador: {entrada:?}"
        );
    }
}

/// O1-N1: a pré-carga de um item manual sobrevive à virada — o item
/// continua a ser o próximo e o áudio pré-carregado mantém-se.
#[test]
fn virada_automatica_mantem_precarga_de_item_manual() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    motor.adicionar_manual(
        QueueItemKind::Musica,
        "Dedicatória".to_string(),
        Some(PathBuf::from("/radio/Comerciais/0055 - Cliente X.wav")),
        QueueOrigin::Manual,
    );
    let erros = motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    let alvo = motor
        .preparar_precarga()
        .expect("o item manual é o próximo a pré-carregar");
    assert_eq!(alvo.queue_item.title, "Dedicatória");
    let audio = DecodedAudio {
        samples: vec![0.0; 8820],
        sample_rate: 44100,
        channels: 2,
    };
    assert!(motor.instalar_precarga(alvo, audio), "a pré-carga instala");
    assert!(motor.estado().proximo.is_some());

    motor.limpar_fila_preservando_manuais();

    assert_eq!(motor.tamanho_fila(), 1);
    let proximo = motor.estado().proximo.expect("a pré-carga sobreviveu");
    assert_eq!(proximo.titulo, "Dedicatória");
}

/// O1-N1: a pré-carga de um item programado é descartada com ele na
/// virada — não fica um pré-carregado órfão a apontar para um item
/// que já não está na fila.
#[test]
fn virada_automatica_descarta_precarga_de_item_programado() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let mut motor = motor_teste(3000);
    let erros = motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    assert!(erros.is_empty());
    let alvo = motor
        .preparar_precarga()
        .expect("há um item programado para pré-carregar");
    let audio = DecodedAudio {
        samples: vec![0.0; 8820],
        sample_rate: 44100,
        channels: 2,
    };
    assert!(motor.instalar_precarga(alvo, audio), "a pré-carga instala");
    assert!(motor.estado().proximo.is_some());

    motor.limpar_fila_preservando_manuais();

    assert_eq!(motor.tamanho_fila(), 0);
    assert!(
        motor.estado().proximo.is_none(),
        "sem fila não há pré-carregado"
    );
}
