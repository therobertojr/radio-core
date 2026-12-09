//! Contadores sequenciais persistentes (NF-A2).
//!
//! Os blocos da grade com `REGRA=sequencial` tocavam sempre a
//! partir do primeiro ficheiro: o contador vivia dentro de cada
//! `Resolver` e cada carga/reposição criava um `Resolver` novo.
//!
//! Aqui o contador vive num ficheiro JSON (`playit-sequencial.json`,
//! na pasta base da rádio), um por pasta (chave = caminho completo
//! da pasta): a sequência atravessa cargas, reposições, virares do
//! dia e reinícios do programa. O formato é o mesmo do rodízio dos
//! Spaces (`playit-rodizio.json`) — um mapa nome → contador.
//!
//! Ficheiro em falta ou corrompido = contadores a zero (a sequência
//! recomeça do primeiro ficheiro, sem quebrar o ar). Falha ao
//! guardar = a sequência continua na sessão, só não atravessa o
//! reinício (o chamador regista o erro em log — NF-B2).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Nome do ficheiro de contadores na pasta base da rádio.
pub const NOME_FICHEIRO_SEQUENCIAL: &str = "playit-sequencial.json";

/// Lê os contadores do ficheiro na pasta base. Em falta ou
/// corrompido → mapa vazio.
pub fn carregar(base: &Path) -> HashMap<PathBuf, usize> {
    let caminho = base.join(NOME_FICHEIRO_SEQUENCIAL);
    let Ok(texto) = std::fs::read_to_string(&caminho) else {
        return HashMap::new();
    };
    let mapa: HashMap<String, usize> = match serde_json::from_str(&texto) {
        Ok(m) => m,
        Err(_) => return HashMap::new(),
    };
    mapa
        .into_iter()
        .map(|(pasta, contador)| (PathBuf::from(pasta), contador))
        .collect()
}

/// Guarda os contadores no ficheiro na pasta base (cria a pasta se
/// for preciso). Devolve o erro para o chamador registar em log.
pub fn guardar(base: &Path, contadores: &HashMap<PathBuf, usize>) -> Result<(), String> {
    let mapa: HashMap<String, usize> = contadores
        .iter()
        .map(|(pasta, contador)| (pasta.to_string_lossy().into_owned(), *contador))
        .collect();
    let json = serde_json::to_string_pretty(&mapa)
        .map_err(|e| format!("Não foi possível serializar os contadores sequenciais: {e}"))?;
    let caminho = base.join(NOME_FICHEIRO_SEQUENCIAL);
    std::fs::write(&caminho, json).map_err(|e| {
        format!(
            "Não foi possível escrever {}: {e}",
            caminho.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_teste(nome: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("playit-sequencial-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("criar pasta de teste");
        dir
    }

    #[test]
    fn ida_e_volta_por_pasta() {
        let base = base_teste("ida-e-volta");
        assert!(carregar(&base).is_empty(), "sem ficheiro → vazio");
        let mut contadores = HashMap::new();
        contadores.insert(PathBuf::from("/radio/Musicas"), 7usize);
        contadores.insert(PathBuf::from("/radio/Musicas_FM"), 2usize);
        guardar(&base, &contadores).expect("guardar");
        let lidos = carregar(&base);
        assert_eq!(lidos.get(&PathBuf::from("/radio/Musicas")), Some(&7));
        assert_eq!(lidos.get(&PathBuf::from("/radio/Musicas_FM")), Some(&2));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ficheiro_corrompido_volta_a_vazio() {
        let base = base_teste("corrompido");
        std::fs::write(base.join(NOME_FICHEIRO_SEQUENCIAL), "{ isto não é json").unwrap();
        assert!(carregar(&base).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
