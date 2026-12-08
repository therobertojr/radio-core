# Registro de ficheiros — tipo, código único e validade

Como cada ficheiro de áudio registado (comercial, vinheta, locução,
música, trilha, texto) ganha um tipo, um código único e uma validade
opcional — e como o motor usa esse cadastro para decidir o que vai ao
ar. Fonte: `src/registro_ficheiros.rs` (`RegistroFicheiros`,
`FicheiroRegistado`, `TipoFicheiro`), `src/resolver.rs`
(`Resolver::com_registros`) e `src/audio.rs` (`epoch_de_iso8601`,
`iso8601_de_epoch`).

---

## 1. O modelo

### 1.1 `FicheiroRegistado`

| Campo | Tipo | O que é |
|---|---|---|
| `ficheiro` | string | Caminho completo do ficheiro (como registado) |
| `nome` | string | Nome do ficheiro, derivado do caminho |
| `tipo` | `comercial` \| `vinheta` \| `locucao` \| `musica` \| `trilha` \| `texto` | Tipo do material |
| `codigo` | string \| null | Código único (ver §2); `null` = sem código |
| `sha256` | string \| null | SHA-256 (hash de auditoria) |
| `md5` | string \| null | MD5 (só compatibilidade) |
| `duracao_ms` | número \| null | Duração medida no registo |
| `registado_em` | número | Instante do registo (segundos desde a época Unix, UTC) |
| `valido_de` | número \| null | Início da validade (época Unix); `null` = sem limite |
| `valido_ate` | número \| null | Fim da validade (época Unix); `null` = sem limite |

### 1.2 `RegistroFicheiros` — o ficheiro `registos.json`

O cadastro central vive em **`registos.json` na pasta base da rádio**
(o mesmo ficheiro que o Play It! e o Make It! leem). Formato v1:

```json
{
  "versao": 1,
  "ficheiros": [
    {
      "ficheiro": "C:\\Radio\\Comerciais\\0055 - Cliente X.mp3",
      "nome": "0055 - Cliente X.mp3",
      "tipo": "comercial",
      "codigo": "55",
      "sha256": "…",
      "md5": "…",
      "duracao_ms": 30000,
      "registado_em": 1796265600,
      "valido_de": 1796265600,
      "valido_ate": 1798857600
    }
  ]
}
```

- Ficheiro inexistente → registro vazio (não é erro).
- `registos.json` inválido (ex.: o mesmo código em dois ficheiros de
  tipos diferentes) é recusado ao carregar, com erro claro.

### 1.3 Sidecars `<ficheiro>.registro.json`

O Registrar escreve um sidecar ao lado de cada áudio, com os mesmos
dados (tipo, código, validade em ISO 8601). **Compatibilidade:**
sidecars antigos não têm `tipo`, `valido_de` nem `valido_ate` — ao
ler, o tipo é inferido da pasta do ficheiro (`Comerciais/` →
comercial, …; pastas desconhecidas dão `musica`) e a validade fica
vazia (veicula sempre). Ver `FicheiroRegistado::a_partir_de_sidecar`.

---

## 2. Código único

Regras de `validar_codigo_arquivo` (código de **ficheiro**, diferente
de `codigos::validar_codigo`, que é para códigos de **pastas**):

- 1 a 10 caracteres, só letras `A–Z` e números `0–9` (maiúsculas).
- Não pode colidir com os reservados `VH` / `VHC` / `HC` / `TEMP`.
- **Os códigos numéricos são permitidos** (ao contrário dos códigos de
  pastas): um comercial pode ter código `55`. Os números comparam-se
  ignorando os zeros à esquerda (`chave_codigo`: `055` = `55`).
- **Um código por ficheiro** — com uma exceção: vários **comerciais**
  podem partilhar o mesmo código, para o rodízio de spots do mesmo
  cliente. Um ficheiro não-comercial nunca pode usar um código já
  atribuído, e um comercial nunca pode roubar o código de um ficheiro
  de outro tipo. Registar o mesmo ficheiro outra vez **atualiza** o
  registo (tipo, código, validade) em vez de duplicar.
- Os comerciais sem código recebem o próximo código numérico livre
  (`RegistroFicheiros::proximo_codigo_numerico`, faixa `0001`–`9999`).
- **`TEMP` descontinuado (08/12/2026):** a emissora não usa leitura de
  temperatura. `TEMP` continua reservado (não pode ser usado num
  ficheiro nem recriado como código de pasta), mas já não resolve nem
  é um código padrão — mapas com `TEMP` dão um aviso de validação e o
  item é descartado, sem quebrar o mapa.

---

## 3. Validade

`FicheiroRegistado::esta_valido(agora)`:

- Sem `valido_de` nem `valido_ate` → **veicula sempre**: desde o
  registo, só para quando o código sai do mapa/grade ou o registo é
  removido. A UI mostra “Sem validade — veicula desde o registo”.
- Com limites, o ficheiro só veicula dentro do intervalo — **os
  limites são incluídos** (veicula no instante exato de início e no
  instante exato de fim).
- Se ambos existirem, o fim tem de ser depois do início (validado em
  `FicheiroRegistado::novo` e ao guardar no Gestor).
- `descricao_validade()` devolve o texto legível para a UI
  (“Sem validade — veicula desde o registo” ou “Válido de … até …”,
  datas em ISO 8601 no fuso da emissora, `-03:00`).

As datas ISO 8601 sem fuso leem-se como hora da emissora
(`epoch_de_iso8601(iso, -180)`, o inverso de `iso8601_de_epoch`).

---

## 4. Como o motor trata a validade

O resolvedor só verifica validade quando a aplicação lhe entrega o
cadastro: `Resolver::com_registros(registro, agora_epoch)`, com
`agora_epoch` do relógio do sistema (o `Clock` do core). Sem o
cadastro, ficheiros sem registo veiculam sempre (compatibilidade com
o acervo antigo).

Com o cadastro ligado:

- **Rodízio só entre os válidos**: ao resolver um código, o sorteio
  (`sortear_audio`, `por_codigo_numerico`) escolhe só entre os
  ficheiros registados válidos nesse instante.
- **Salto com motivo**: se nenhum ficheiro válido existir para o
  código, `resolver_item` devolve `None` e
  `Resolver::motivo_ultimo_salto()` explica porquê (“fora da
  validade”). O motor salta o item, regista o motivo no log de
  execução e segue para o próximo — sem parar o ar. O mesmo vale
  para ficheiros de pasta sorteados (`filtrar_validos`) e para o
  ficheiro exato (`FicheiroExato`).
- **O Make It! usa o mesmo mecanismo** na validação do mapa
  (`validar_mapa_com_ficheiros`, à hora atual): um item sem ficheiro
  válido aparece como “fora da validade” em vez de “ficheiro em
  falta”, antes de ir ao ar.

---

## 5. Testes

`tests/registro_ficheiros_tests.rs` cobre: validade (dentro/fora do
intervalo, limites incluídos, sem validade resolve sempre), rodízio
só entre válidos, vinheta expirada fora do sorteio, código duplicado
recusado (e mesmo ficheiro a atualizar), sidecar antigo (sem
tipo/validade) e novo, ISO 8601 de ida e volta, e
`registos.json` com código duplicado recusado ao carregar.
