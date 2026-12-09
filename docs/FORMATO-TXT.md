# Formato do mapa / grade em `.txt`

> **Cópia canônica da gramática.** Este documento, no repositório
> `radio-core`, é a única fonte da gramática do `.txt`. As cópias em
> `play-it/docs/FORMATO-TXT.md`, `make-it/docs/FORMATO-TXT.md` e
> `docs/formato-mapa-txt.md` (raiz do projeto) são só apontadores para
> aqui. Em caso de conflito, **vale este documento** — e a divergência
> corrige-se no mesmo commit.
>
> No GitHub: <https://github.com/therobertojr/radio-core/blob/main/docs/FORMATO-TXT.md>

**Fonte:** `guia-design-automacao-radio.md` §5.1. Este documento é a
especificação da gramática. O parser do `radio-core`
(`src/map_parser.rs`, partilhado pelo Play It! e pelo Make It!)
implementa exatamente o que está aqui — e qualquer mudança de gramática
atualiza este documento no mesmo commit.

**Princípio:** o `.txt` é o contrato. O operador monta mapa e grade no
Bloco de Notas se quiser; o Make It! é só um editor mais confortável
do mesmo ficheiro. O Play It! lê o `.txt` puro, sem precisar do
Make It! instalado.

> ✅ **Confirmado com a emissora em 08/12/2026:** os códigos
> `VH` / `VHC` / `HC` são os códigos padrão da emissora. O código `TEMP` (temperatura) foi descontinuado em 08/12/2026 e já não resolve — mapas com `TEMP` dão um aviso de validação.
> Além disso, os códigos são **personalizáveis** — ver
> §2.5 (ex.: `VHTV`, `VHTVP1`, `VHTVP2`).

---

## 1. Ficheiros

Um ficheiro por dia, na pasta `Mapas/` (comerciais) e `Grades/` (musical):

```text
Mapas/
  2026-12-08-seg.txt          ← mapa comercial do dia
  2026-12-08-seg-musical.txt  ← grade musical do dia (ou grade semanal)
Grade-Semanal/
  seg.txt  ter.txt  qua.txt  qui.txt  sex.txt  sab.txt  dom.txt
```

Ficheiros no disco (exemplo do guia §7):

```text
~/Radio/
  Musicas_FM/  Vinhetas/  Comerciais/  Trilhas/  HoraCerta/  Textos/
  Mapas/2026-12-08-seg.txt
  Grades/Semanal/seg.txt
  Gravacoes/2026-12-08/2026-12-08_06-00-00_mix.mp3
  radio.db            ← SQLite
  pastas.json         ← espelho legível das pastas registadas
```

### 1.1 Nome do ficheiro do mapa

Use o padrão `AAAA-MM-DD-<dia>.txt` — ex.: `2026-12-08-seg.txt`.
O Play It! carrega o mapa que o operador escolher; a escolha do mapa
do dia pela data ainda está em curso (Fase 0 do plano de execução,
achado AU-C1) — até lá, confirme o ficheiro carregado na tela do
Play It! antes de ir ao ar.

### 1.2 Codificação e fim de linha

- Texto puro (UTF-8, sem BOM).
- Fim de linha `LF` ou `CRLF` — o parser aceita os dois (o Bloco de
  Notas do Windows escreve `CRLF`; o editor do Linux escreve `LF`).
- Sem formatação: nada de negrito, cores ou tabelas. É texto.

---

## 2. Mapa comercial — gramática

### 2.1 Sintaxe

```text
# Comentário — linha que começa com # é ignorada
# Formato: HH:MM <item>[, <item> ...]
# item = código numérico (comercial) | VH | VHC | HC | TRILHA:<codigo> | TEXTO:<codigo> | MUS:<codigo>
```

- Uma linha por horário de break; os itens são tocados na ordem em
  que aparecem, separados por vírgula (espaços opcionais).
- Aceitar `HH:MM` e `H:MM` (ex.: `6:00` vale como `06:00`).
- Linhas vazias e linhas `# comentário` são ignoradas.
- Um horário pode repetir-se; **a ordem das linhas é a ordem de
  execução**.
- Código desconhecido → aviso de validação, item marcado a vermelho,
  **não** quebra o resto do mapa.
- Ficheiro em falta no horário → o Play It! salta o item e regista no
  log; o Make It! mostra “em falta” antes de ir ao ar.

### 2.2 Códigos reservados

| Código | Significado | Resolução |
|---|---|---|
| `VH` | Vinheta de hora / vinheta genérica | Pasta `Vinhetas/` — sorteio ou ficheiro `VH.mp3` |
| `VHC` | Vinheta de hora certa | Pasta `Vinhetas/` |
| `HC` | Hora certa (voz) | Pasta `HoraCerta/` — ficheiros `HH` + `MM` |
| `55`, `23`… | Comercial / spot por código numérico | Pasta `Comerciais/` — ficheiro cujo nome começa pelo código, ex.: `0055 - Cliente X.mp3` |
| `MUS:<codigo>` | Música por código | Pasta `Musicas/` |
| `TRILHA:<codigo>` | Trilha | Pasta `Trilhas/` |
| `TEXTO:<codigo>` | Texto ao vivo (`.rtf`/`.txt`) | Pasta `Textos/` |

**Sobre `TEMP` (descontinuado em 08/12/2026):** a emissora não usa
leitura de temperatura; o código deixou de resolver e deixou de ser
um código padrão, mas continua reservado para não poder ser recriado
com outro significado. Mapas com `TEMP` dão um aviso de validação
("código descontinuado") e o item é descartado, sem quebrar o mapa.

**Sobre os prefixos `MUS:` / `TRILHA:` / `TEXTO:`:** estão
confirmados no resolvedor do `radio-core` (`src/resolver.rs`) — não
são proposta. Não invente outros prefixos sem atualizar esta tabela
e a gramática.

**Sobre o sufixo `-R` (refrão, NF-DOC-4):** `MUS:<código>-R` é **erro
de validação** — o refrão ainda não é suportado. O item é descartado
(com aviso) e o resto do mapa/grade lê-se na mesma; escreva a música
sem o sufixo (`MUS:1234`).

**Sobre os códigos numéricos:** o código é a chave; a pasta
registada resolve código → ficheiro. O ficheiro chama-se, por
exemplo, `0055 - Cliente X.mp3` (código com zeros à esquerda + nome
do cliente). O zero à esquerda é convenção de organização, não
obrigação do parser: o que o parser vê é o número `55` no mapa, e
quem resolve é a pasta registada.

### 2.3 Exemplo — mapa de exemplo 06:00–08:00

```text
06:00 VH, 55, 23, VH, 62, 12, VH, 42, VHC, HC
06:15 VH, 45, HC, 18, 03, VHC, HC
06:30 VH, 23, 62, 12, 42, 55, VHC, HC
08:00 VH, 23, 62, 12, 42, 55, VHC, HC
```

Às 08h00 o sistema toca uma vinheta `VH`, os comerciais `23`, `62`,
`12`, `42`, `55` e a vinheta de hora certa `VHC` junto com `HC`.
**O código numérico é a chave; a pasta registada resolve código →
ficheiro.**

### 2.4 Exemplo comentado — um dia na emissora

```text
# Mapa comercial — segunda-feira, 2026-12-08
# Pasta Comerciais/: o nome do ficheiro começa pelo código (0055 - Cliente X.mp3)

06:00 VH, 55, 23, VH, 62, 12, VH, 42, VHC, HC
06:15 VH, 45, HC, 18, 03, VHC, HC
07:00 VH, 12, 42, 55, 23, 62, VHC, HC
07:30 VH, 23, 62, VHC, HC
08:00 VH, 23, 62, 12, 42, 55, VHC, HC
12:00 VH, 55, 23, TRILHA:01, TEXTO:02, VHC, HC
18:00 VH, 62, 12, 42, VHC, HC
```

Este exemplo é o ficheiro `fixtures/exemplo-mapa-2026-12-08-seg.txt`.

---

### 2.5 Códigos personalizáveis

**Confirmado pelo Roberto em 08/12/2026:** os códigos da emissora são
os padrões `VH` / `VHC` / `HC` — mas têm de ser
personalizáveis. O uso típico são vinhetas sazonais: no verão, uma
pasta própria sob o código `VHTV`, e vinhetas de passagem `VHTVP1`,
`VHTVP2`, etc. No inverno, o equivalente seria `VHTI`.

Os códigos personalizados vivem num ficheiro JSON, `codigos.json`,
ao lado dos mapas (o `radio-core` lê-o com
`RegistroCodigos::carregar_de_ficheiro`; ver `src/codigos.rs` e
`fixtures/codigos-exemplo.json`):

```json
{
  "versao": 1,
  "personalizados": [
    {
      "codigo": "VHTV",
      "descricao": "Vinhetas de verão — sorteio na pasta",
      "tipo": "PastaSorteio",
      "pasta": "Vinhetas/Verao",
      "padrao_arquivo": null,
      "modo": "SorteioNaPasta"
    },
    {
      "codigo": "VHTVP1",
      "descricao": "Vinheta de passagem de verão 1",
      "tipo": "Vinheta",
      "pasta": "Vinhetas/Verao",
      "padrao_arquivo": "passagem1.mp3",
      "modo": "FicheiroExato"
    },
    {
      "codigo": "VHTVP2",
      "descricao": "Vinheta de passagem de verão 2",
      "tipo": "Vinheta",
      "pasta": "Vinhetas/Verao",
      "padrao_arquivo": "passagem2.mp3",
      "modo": "FicheiroExato"
    }
  ]
}
```

**Campos:** `codigo` (o código no mapa); `descricao` (texto para o
operador); `tipo` (`Vinheta` | `VinhetaHora` | `HoraCerta` |
`Comercial` | `Musica` | `Trilha` | `Texto` |
`PastaSorteio`); `pasta` (relativa à pasta da rádio, ex.:
`Vinhetas/Verao`); `padrao_arquivo` (ficheiro exato dentro da pasta,
só no modo `FicheiroExato`; `null` nos outros modos);
`modo` (`FicheiroExato` — toca esse ficheiro; `SorteioNaPasta` —
sorteia um ficheiro da pasta a cada execução; `SequencialNaPasta` —
toca os ficheiros por ordem).

**Regras de validação** (função `validar_codigo`, testada em
`tests/codigos_tests.rs`): só letras `A–Z` e dígitos `0–9`, no máximo
10 caracteres, sem espaços (minúsculas são normalizadas para
maiúsculas). Não pode colidir com `VH` / `VHC` / `HC` / `TEMP`, nem
ser só numérico — códigos só com dígitos são comerciais.

**Como o Play It! resolve:** ao encontrar `VHTV` no mapa, procura o
código no registro; se existir, resolve pasta + modo (sorteio na
pasta `Vinhetas/Verao`, ou o ficheiro exato `passagem1.mp3` para
`VHTVP1`). Se o código **não** estiver no registro, o parser dá o
erro não-fatal de sempre — “Código desconhecido” — e o item é
descartado sem quebrar o resto do mapa. Ou seja: criar o código no
registro **antes** de o usar no mapa; o Make It! assinala-o como
desconhecido na validação pré-ar se faltar.

**Como criar/editar (Make It! — tela “Cadastro de Códigos”, aba
Cadastro de Códigos):** um formulário com os campos acima, com a
validação aplicada ao guardar, e a lista dos códigos existentes com
a pasta e o modo de cada um. Quem preferir editar à mão pode editar
o `codigos.json` diretamente (ou com o exemplo
`fixtures/codigos-exemplo.json` como base) — o formato é o mesmo
que a tela escreve.

Exemplo de mapa com códigos personalizados:

```text
08:00 VHTV, 55, VHTVP1, VHC, HC
```

### 2.6 Marcadores de modo do bloco — FIXO / DESCARTE / LOCKED

Uma linha do mapa com só o horário e a palavra do modo declara o
modo de relógio operacional do bloco que começa nesse horário (não é
um horário com itens):

```text
06:00 VH, 55, 23
07:00 FIXO
07:00 VH, 12, 42, VHC, HC
08:00 DESCARTE
08:00 VH, 23, 62, VHC, HC
```

| Marcador | Significado |
|---|---|
| `HH:MM FIXO` | O bloco começa à hora exata e **corta o item anterior** (com fade-out). Uso típico: blocos comerciais, que não podem atrasar. |
| `HH:MM DESCARTE` | O bloco **espera o item atual terminar** e descarta as inserções que ultrapassam o início do próximo bloco. Não corta áudio no meio. |
| `HH:MM LOCKED` | O bloco **não se edita no ar**: não se pode adicionar, remover nem mover inserções dele. O bloqueio faz-se ao escrever o mapa/grade e desfaz-se editando o `.txt` — nesta versão não há botão nem comando para bloquear/desbloquear (ação 15 da tabela de permissões, sem UI). |
| (sem marcador) | Bloco normal: segue a fila em sequência; se atrasar, começa atrasado e o atraso fica no log. |

Regras:

- O marcador vale para o bloco que começa **nesse horário**; um
  marcador sem horário com itens nesse mapa é ignorado.
- Quando há grade do dia, a agenda vem da grade (ver §3.1,
  segmento `MODO=`); os marcadores do mapa não se aplicam nesse dia.
- `FIXO` a meio de uma linha de itens (`07:00 FIXO, 55`) **não** é
  marcador: `FIXO` aí é código desconhecido e dá erro de validação.
  O marcador é só a linha com o horário e a palavra do modo.

## 3. Grade musical (`.txt` semanal)

O operador pode escrever a grade item a item (`06:05 MUS:1234`) se
quiser controlo total, ou por blocos com regras de sorteio. O Make It!
só precisa de gerar o mesmo ficheiro.

### 3.1 Sintaxe de blocos

```text
# seg.txt — blocos musicais de segunda-feira
# BLOCO HH:MM-HH:MM | PASTA=<nome> | REGRA=<regra> | META=<estilo>:<n> | MODO=<modo>
# REGRA: sorteio | sequencial | sem_repetir_2h | sem_repetir_artista_1h
# MODO: normal | FIXO | DESCARTE | LOCKED (sem MODO=, o bloco é normal)

BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sem_repetir_artista_1h | META=sertanejo:40%,pop:30%,mpb:30%
BLOCO 09:00-12:00 | PASTA=Musicas_FM | REGRA=sorteio
BLOCO 12:00-13:00 | PASTA=Musicas_FM | REGRA=sequencial
BLOCO 07:00-07:05 | PASTA=Comerciais | REGRA=sorteio | MODO=FIXO
```

Este exemplo é o ficheiro `fixtures/grade-seg.txt`.

| Campo | Obrigatório | Significado |
|---|---|---|
| `BLOCO HH:MM-HH:MM` | Sim | Intervalo do bloco. O fim é exclusivo: `06:00-09:00` cobre até às 09:00. |
| `PASTA=<nome>` | Sim | Nome da pasta registada (ex.: `Musicas_FM`). |
| `REGRA=<regra>` | Não (por padrão: `sorteio`) | Como escolher as músicas: ver a tabela abaixo. |
| `META=<estilo>:<n>,...` | Não | Metas por estilo, em percentagem. Têm de somar 100%. |
| `MODO=<modo>` | Não (por padrão: `normal`) | Modo de relógio operacional do bloco: `FIXO` (começa à hora exata, corta o item anterior), `DESCARTE` (espera o item terminar e descarta a sobra) ou `LOCKED` (o bloco não se edita no ar). É a forma de autoria dos modos nesta versão — ver §2.6. Os segmentos aceitam-se em qualquer ordem. |

**Regras de sorteio:**

| Regra | Significado |
|---|---|
| `sorteio` | Escolha aleatória dentro da pasta. |
| `sequencial` | Toca os ficheiros por ordem (alfabética ou de cadastro). |
| `sem_repetir_2h` | Não repete a mesma música dentro de 2 horas. |
| `sem_repetir_artista_1h` | Não repete o mesmo artista dentro de 1 hora. |

**Metas por estilo:** `META=sertanejo:40%,pop:30%,mpb:30%` quer dizer
que, em 10 músicas do bloco, cerca de 4 são sertanejo, 3 pop e 3 MPB.
O estilo vem do género (ID3) da música, guardado no cadastro. As
metas têm de somar 100% — o editor do Make It! recusa o bloco se não
somarem, e o parser também valida a soma (um bloco com metas a somar
60% ou 140% dá erro de validação).

**Blocos e buracos:** se houver um intervalo sem bloco (ex.: nada
entre as 13:00 e as 18:00), a validação do Make It! assinala o buraco
como aviso. O ideal é cobrir o dia inteiro com blocos. Dois blocos do
mesmo dia não se podem sobrepor.

> **Blocos noturnos (atravessam a meia-noite):** o parser aceita
> `BLOCO 22:00-06:00` — fim ≤ início é travessia da meia-noite,
> nunca erro. A grade do dia D cobre 22:00 de D até 06:00 de D+1 e
> a madrugada pertence ao dia anterior.

### 3.2 Grade item a item (controlo total)

```text
# Grade musical — segunda-feira, 2026-12-08 (itens fixos)
06:05 MUS:1234
06:09 MUS:0871
06:13 VH
06:14 MUS:0452
```

---

## 4. Regras do parser (implementação)

Partilhar o mesmo código no Play It! e no Make It! (`src/map_parser.rs`):

1. Ignorar linhas vazias e `# comentário`; aceitar `HH:MM` e `H:MM`.
2. Um horário pode repetir-se; a ordem das linhas é a ordem de
   execução.
3. Código desconhecido → erro com nº da linha na validação, item
   marcado, sem quebrar o resto do mapa.
4. Ficheiro em falta → Play It! salta e regista; Make It! assinala
   “em falta” antes de ir ao ar.
5. O Make It! lê e escreve estes `.txt` **sem os reformatar
   destrutivamente** (preservar comentários e ordem). Exportar também
   `.json` para o Play It! e `.csv` para conferência.

No `radio-core`, a ida e volta de ordem e itens é garantida por
`format_map` (ver `tests/map_parser_tests.rs`, caso 5). Os comentários
não são guardados no `MapFile` — o parser ignora-os por especificação;
a preservação de comentários pertence ao editor (Make It!).

## 5. Testes do parser (casos mínimos)

Estes casos vêm do guia §8.4, Prompt 1 — o parser tem de passar em
todos (ver `tests/map_parser_tests.rs`):

1. O exemplo das 06:00–08:00 (§2.3)
   é lido sem erros, na ordem, com os códigos certos por horário.
2. Linhas `# comentário` e linhas vazias são ignoradas.
3. `6:00` é aceite como `06:00`.
4. Código desconhecido (ex.: `ZZ`) devolve erro com o nº da linha e
   não impede a leitura do resto do mapa.
5. Um `.txt` escrito pelo Make It! é lido pelo parser sem alterações
   — ida e volta sem perda de comentários nem de ordem.

6. Códigos personalizáveis (§2.5): `VHTV` / `VHTVP1` / `VHTVP2` são
   aceites quando estão no registro (`tests/codigos_tests.rs`) e dão
   erro não-fatal quando não estão.

## 6. Validação antes de ir ao ar (o que o Make It! verifica)

- Comerciais sem ficheiro na pasta registada.
- Repetições de artista/música dentro da janela da regra do bloco.
- Buracos na grade (blocos sem cobertura).
- Códigos desconhecidos.

Mensagem de exemplo: “Esta grade tem 3 comerciais sem ficheiro e 1
repetição de artista em 40 min” — com um clique para corrigir.
