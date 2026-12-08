//! Ring buffer SPSC (um produtor, um consumidor) de amostras `f32`.
//!
//! É a peça que separa o motor do callback de áudio (guia §3.2,
//! AGENTS.md §3):
//!
//! - A **thread produtora** (motor) empurra PCM para aqui com
//!   [`RingBuffer::empurrar`].
//! - O **callback de áudio** (cpal) só drena daqui com
//!   [`RingBuffer::drenar`] — sem alocar, sem lock, sem ler ficheiros.
//!
//! A implementação usa dois índices atómicos (`AtomicUsize`) e um
//! `Box<[f32]>` de capacidade potência de 2. Só há **um** produtor e
//! **um** consumidor — usar com dois produtores ou dois consumidores
//! é erro de programação e dá resultados errados (não há proteção
//! contra isso, de propósito: qualquer `Mutex` aqui derrotaria o
//! objetivo).
//!
//! # Segurança
//!
//! `empurrar`/`drenar` são `&self` (o buffer é partilhado por
//! `Arc<RingBuffer>` entre as threads) e usam `unsafe` apenas para
//! copiar amostras para dentro/fora do `Box<[f32]>` — o acesso é
//! exclusivo por construção: o produtor só escreve na zona entre
//! `escrita` e `leitura`, e o consumidor só lê na zona entre
//! `leitura` e `escrita`. Os índices usam `Release`/`Acquire` para
//! ordenar as escritas de dados antes do avanço do índice.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Ring buffer de amostras `f32` com um produtor e um consumidor.
pub struct RingBuffer {
    buffer: Box<[f32]>,
    /// Capacidade em amostras (sempre potência de 2).
    mascara: usize,
    leitura: AtomicUsize,
    escrita: AtomicUsize,
}

impl RingBuffer {
    /// Cria um ring buffer com pelo menos `capacidade` amostras
    /// (arredondada para a potência de 2 seguinte; mínimo 1024).
    pub fn novo(capacidade: usize) -> Self {
        let mut cap = 1024usize;
        while cap < capacidade {
            cap *= 2;
        }
        Self {
            buffer: vec![0.0; cap].into_boxed_slice(),
            mascara: cap - 1,
            leitura: AtomicUsize::new(0),
            escrita: AtomicUsize::new(0),
        }
    }

    /// Capacidade total, em amostras.
    pub fn capacidade(&self) -> usize {
        self.mascara + 1
    }

    /// Amostras disponíveis para leitura.
    pub fn disponiveis(&self) -> usize {
        self.escrita.load(Ordering::Acquire) - self.leitura.load(Ordering::Acquire)
    }

    /// Espaço livre, em amostras.
    pub fn livre(&self) -> usize {
        self.capacidade() - self.disponiveis()
    }

    /// `true` se não houver amostras para ler.
    pub fn vazio(&self) -> bool {
        self.disponiveis() == 0
    }

    /// Empurra amostras para o buffer (só a thread produtora).
    ///
    /// Devolve o nº de amostras aceites (pode ser menor que o pedido
    /// se o buffer estiver cheio — o resto é descartado pelo produtor,
    /// que volta a tentar no próximo ciclo).
    pub fn empurrar(&self, amostras: &[f32]) -> usize {
        let livre = self.livre();
        let n = amostras.len().min(livre);
        if n == 0 {
            return 0;
        }
        let escrita = self.escrita.load(Ordering::Relaxed);
        let inicio = escrita & self.mascara;
        let primeira = (self.capacidade() - inicio).min(n);
        // SAFETY: `inicio + primeira` e `0 + (n - primeira)` estão
        // dentro do buffer e não se sobrepõem à zona de leitura (o
        // produtor só escreve no espaço livre, ver `livre()`).
        unsafe {
            let dst = self.buffer.as_ptr() as *mut f32;
            std::ptr::copy_nonoverlapping(amostras.as_ptr(), dst.add(inicio), primeira);
            if n > primeira {
                std::ptr::copy_nonoverlapping(amostras.as_ptr().add(primeira), dst, n - primeira);
            }
        }
        self.escrita.store(escrita + n, Ordering::Release);
        n
    }

    /// Drena até `saida.len()` amostras para `saida` (só o callback
    /// de áudio). As posições que ficam por preencher — quando o
    /// buffer tem menos amostras do que o pedido — são postas a `0.0`
    /// (silêncio) e a função devolve quantas amostras reais foram
    /// lidas.
    ///
    /// **Nunca aloca, nunca faz lock, nunca lê ficheiros.**
    pub fn drenar(&self, saida: &mut [f32]) -> usize {
        let disponiveis = self.disponiveis();
        let n = saida.len().min(disponiveis);
        let leitura = self.leitura.load(Ordering::Relaxed);
        let inicio = leitura & self.mascara;
        let primeira = (self.capacidade() - inicio).min(n);
        // SAFETY: como em `empurrar`, as cópias ficam dentro do buffer
        // e na zona que o consumidor pode ler.
        unsafe {
            let src = self.buffer.as_ptr();
            std::ptr::copy_nonoverlapping(src.add(inicio), saida.as_mut_ptr(), primeira);
            if n > primeira {
                std::ptr::copy_nonoverlapping(src, saida.as_mut_ptr().add(primeira), n - primeira);
            }
        }
        self.leitura.store(leitura + n, Ordering::Release);
        for s in &mut saida[n..] {
            *s = 0.0;
        }
        n
    }
}

// `RingBuffer` é partilhado entre threads por `Arc`: o `Box<[f32]>`
// só é tocado nas zonas exclusivas do produtor/consumidor (ver o
// cabeçalho), e os índices são atómicos. O `Sync` é, por isso, seguro
// — com a condição documentada de haver UM produtor e UM consumidor.
// SAFETY: ver o cabeçalho do módulo.
unsafe impl Send for RingBuffer {}
unsafe impl Sync for RingBuffer {}
