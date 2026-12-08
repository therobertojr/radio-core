# Execução — testar, compilar e usar como dependência

Pré-requisito: Rust instalado (ver [INSTALACAO.md](INSTALACAO.md)). Todos
os comandos correm dentro da pasta `radio-core/`.

## Testes

```bash
cargo test
```

Corre os testes de integração em `tests/`:

- `tests/map_parser_tests.rs` — os 5 casos mínimos da gramática `.txt`
  (exemplo 06:00–08:00 do manual do Playlist Digital 5, comentários e
  linhas vazias, `6:00`, código `ZZ`, ida e volta) + blocos da grade.
- `tests/track_tests.rs` — SHA-256/MD5 de bytes conhecidos e `hash_file`.

Para ver a saída dos testes (`println!`, quando existir):

```bash
cargo test -- --nocapture
```

Para correr só um ficheiro de testes:

```bash
cargo test --test map_parser_tests
```

## Compilação

```bash
cargo build           # modo debug (desenvolvimento)
cargo build --release # modo release (otimizado)
```

A biblioteca compilada fica em `target/debug/libradio_core.rlib` (ou
`target/release/` no modo release).

## Qualidade (o mesmo que o CI corre)

```bash
cargo fmt -- --check   # formatação (falha se houver algo por formatar)
cargo fmt              # formata o código
cargo clippy --all-targets -- -D warnings   # lint; avisos são erros
```

O CI (`.github/workflows/ci.yml`) corre estes três passos no
`ubuntu-latest` e no `windows-latest`, nesta ordem: `fmt --check`,
`clippy` e `cargo test`. Não há build de app neste crate — só da
biblioteca e dos testes.

## Usar o `radio-core` como dependência

### Por caminho (dentro do mesmo workspace)

No `Cargo.toml` da aplicação (Play It! / Make It! / Record It!):

```toml
[dependencies]
radio_core = { path = "../radio-core" }
```

E no código:

```rust
use radio_core::map_parser::parse_map;

let (mapa, erros) = parse_map(&std::fs::read_to_string("Mapas/2026-12-08-seg.txt")?);
for erro in &erros {
    eprintln!("linha {}: {}", erro.line, erro.message);
}
```

### Por git (quando o repositório remoto existir)

```toml
[dependencies]
radio_core = { git = "https://github.com/<organizacao>/radio-core", branch = "main" }
```

> ⚠️ **Ainda não existe repositório remoto**: nesta fatia não foi criado
> repositório no GitHub nem feito push. Substituir `<organizacao>` pelo
> URL real quando o repositório for criado. Para fixar uma versão exata,
> usar `rev = "<commit>"` ou `tag = "v0.1.0"` em vez de `branch`.

### Por versão publicada (futuro)

Quando (e se) o crate for publicado no crates.io, a dependência passa a
ser só `radio_core = "0.1"`. Não é o caso nesta fase — o crate é usado
por caminho ou por git.

## Exemplos rápidos

Ler o mapa do dia e listar os horários:

```rust
use radio_core::map_parser::parse_map;

let texto = std::fs::read_to_string("fixtures/exemplo-mapa-2026-12-08-seg.txt").unwrap();
let (mapa, erros) = parse_map(&texto);
assert!(erros.is_empty());
for entrada in &mapa.entries {
    println!("{:02}:{:02} — {} itens", entrada.hour, entrada.minute, entrada.items.len());
}
```

Calcular os hashes de um ficheiro no cadastro:

```rust
use radio_core::track::hash_file;

let (sha256, md5) = hash_file("Comerciais/0055 - Cliente X.mp3").unwrap();
// sha256 = hash de auditoria; md5 = só compatibilidade.
```

Registar no log o que foi ao ar e exportar CSV:

```rust
use radio_core::play_log::{PlayLog, PlayLogEntry};
use radio_core::queue::QueueOrigin;

let mut log = PlayLog::new();
log.push(PlayLogEntry {
    started_at: "2026-12-08T06:00:00-03:00".to_string(),
    ended_at: Some("2026-12-08T06:00:30-03:00".to_string()),
    track_code: Some("55".to_string()),
    title_snapshot: "Spot Cliente X".to_string(),
    artist_snapshot: String::new(),
    sha256_snapshot: None,
    item_type: "comercial".to_string(),
    origin: QueueOrigin::Programado,
    operator: "operador".to_string(),
    aired: true,
    cut_reason: None,
});
let csv = log.to_csv();
```
