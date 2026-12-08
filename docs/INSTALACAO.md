# Instalação — Rust (via rustup)

O `radio-core` precisa apenas do Rust estável. A instalação faz-se com o
`rustup`, o instalador oficial, no Windows e no Linux. Não é preciso
instalar mais nada: o `cargo` (gestor de pacotes e de build) vem com o
`rustup`.

> Versão usada no desenvolvimento deste scaffold: Rust estável 1.100.1
> (`cargo --version` deve mostrar `1.100.x` ou superior).

## Windows 10/11

### Opção A — instalador do rustup (recomendada)

1. Abrir <https://rustup.rs> no navegador e descarregar `rustup-init.exe`.
2. Correr o instalador e aceitar as opções por defeito (toolchain estável).
3. Fechar e reabrir o terminal (o instalador atualiza o `PATH`).

### Opção B — winget

```powershell
winget install Rustlang.Rustup
```

Depois, fechar e reabrir o terminal.

### Verificar (Windows)

```powershell
cargo --version
rustc --version
```

Saída esperada (versão igual ou superior):

```text
cargo 1.100.1 (3acc79c0c 2026-11-05)
rustc 1.100.1 (20ddd0171 2026-11-25)
```

Se o comando `cargo` não for reconhecido, fechar e reabrir o terminal; se
persistir, verificar se `C:\Users\<utilizador>\.cargo\bin` está no `PATH`.

## Linux — Ubuntu/Debian

Instalar as ferramentas de base e depois o `rustup`:

```bash
sudo apt update
sudo apt install -y curl build-essential pkg-config
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

### Verificar (Linux)

```bash
cargo --version
rustc --version
```

Saída esperada (versão igual ou superior):

```text
cargo 1.100.1 (3acc79c0c 2026-11-05)
rustc 1.100.1 (20ddd0171 2026-11-25)
```

O comando `source "$HOME/.cargo/env"` só é preciso no terminal onde se
fez a instalação; os terminais seguintes já têm o `cargo` no `PATH`.

## Depois da instalação

```bash
cd radio-core
cargo test
```

Se os testes passarem, a instalação está pronta. O passo seguinte está em
[EXECUCAO.md](EXECUCAO.md).

## Atualizar o Rust

```bash
rustup update
```

## Desinstalar

```bash
rustup self uninstall
```
