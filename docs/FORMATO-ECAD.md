# Formato ECAD — ficheiro `.exp`

# ⚠️ A CONFIRMAR — NÃO INVENTAR O LAYOUT DEFINITIVO

> **EM PAUSA (decisão da emissora, 08/12/2026):** a exportação
> `.exp` é desnecessária por enquanto e está fora do âmbito de
> entrega. O relatório de auditoria é o CSV simples
> (`relatorio_auditoria_csv`, no `relatorio.rs`). Este documento e o
> código de validação (`src/ecad.rs`) ficam guardados para o dia em
> que a emissora voltar a precisar da exportação.

**Estado:** o layout real do ficheiro `.exp` **ainda não foi confirmado
com o ECAD nem com um ficheiro `.exp` real da emissora.**

Por isso, neste momento:

- `src/ecad.rs::validate_ecad_record` já valida os dados mínimos de um
  registo (título, artista, duração) — isto não depende do layout.
- `src/ecad.rs::to_exp_line` **devolve sempre `Err`** a explicar o
  bloqueio — de propósito. Não gera nenhuma linha `.exp`.

## O que falta fazer (decisão humana)

1. Confirmar o layout atual do `.exp` com o ECAD ou obter um ficheiro
   `.exp` real da emissora (ver se a emissora já tem um exemplo válido).
2. Documentar o layout **neste ficheiro**: ordem e tamanho dos campos,
   separadores, codificação, quebras de linha e exemplo de linha real
   (anonimizado se preciso).
3. Só depois, implementar `to_exp_line` em `src/ecad.rs` — com testes
   contra um `.exp` real.
4. Validar o `.exp` gerado antes de o entregar (como o Áudio Master faz).

## Porque não adivinhar

Um `.exp` com o layout errado é pior do que nenhum `.exp`: pode ser
rejeitado pelo ECAD (e a emissora só descobrir depois do prazo) ou ser
aceite com dados trocados (títulos/artistas errados no relatório de
direitos autorais). O relatório ECAD nasce do log de execução
(`src/play_log.rs`), cruzado com o cadastro (ID3 + SHA-256) — a fonte
dos dados está pronta; só o formato de saída está por confirmar.

## Referências

- Guia §6.4: o relatório de execução musical (ECAD) sai em `.exp` +
  `.csv` + `.pdf`, com validação do layout antes de exportar.
- Guia §8.5: “ECAD `.exp` com layout errado — confirmar o layout atual
  com o ECAD / com um `.exp` real da emissora antes de codificar o
  exportador.”
- AGENTS.md §6: “Não inventar o layout `.exp` do ECAD.”
