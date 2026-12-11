# Escopo: Retro Hub (nome provisório)
Versão 1 — 2026-12-10 — Status: Aprovado 2026-12-10 (decisões em aberto seguem os padrões sugeridos: SNES+GBA+PS1, Tauri, ScreenScraper/IGDB a validar, nome provisório Retro Hub)

Problema: o proprietário quer jogar jogos retrô sem montar emuladores à mão em cada PC e sem espalhar ROMs por vários computadores. O RomM organiza a biblioteca na web, mas não instala emuladores nem roda o jogo no Windows. O RetroBat instala e roda, mas guarda tudo no PC local (fonte: pedido do proprietário, 10/12/2026).

Dentro:
- Servidor em Rust que guarda as ROMs, escaneia pastas e mostra capas e metadados.
- Painel web onde o proprietário configura a biblioteca e escolhe as ROMs de cada máquina.
- Cliente Windows que instala sozinho 2 ou 3 emuladores já configurados (controle incluído).
- Botão jogar: o cliente baixa a ROM para um cache local, confere o arquivo e abre o emulador.
- Cache com limite de espaço: apaga os jogos mais antigos sozinho, com opção de apagar ao fechar o jogo.
- Saves sincronizados com o servidor ao fechar o jogo.

Fora:
- Jogar no navegador (EmulatorJS). Motivo: não é o foco do cliente nativo; fica para depois.
- Multiusuário, contas e permissões. Motivo: primeiro uso é pessoal; só entra se o proprietário pedir.
- Clientes Linux, macOS ou Android. Motivo: foco inicial é Windows.
- Distribuir ou baixar ROMs de fontes externas. Motivo: o usuário usa só ROMs próprias.
- Mais de 3 emuladores no MVP. Motivo: manter o primeiro entregável pequeno.

Pronto quando:
1. Instalação nova do cliente num PC Windows limpo instala 1 emulador e abre o primeiro jogo em até 10 minutos, em 3 de 3 tentativas — medido com teste manual cronometrado.
2. Apertar jogar numa ROM do servidor baixa, confere o hash e abre o jogo, em 5 de 5 tentativas com sistemas diferentes — medido com teste manual.
3. Save feito no PC A aparece e continua no PC B — medido com teste manual em 2 PCs.

Primeiro entregável: servidor com escaneamento de pasta + cliente Windows que baixa e abre 1 jogo de 1 emulador (ex.: SNES) — data: a combinar — prova: baixar do servidor para o cache e lançar o emulador funciona de ponta a ponta.

Riscos:
- Jogos grandes (PS2, GameCube) demoram demais no primeiro download — sinal: espera acima de 2 min na rede de casa — resposta: barra de progresso, pré-download de favoritos, limitar o MVP a sistemas leves.
- Emuladores mudam link ou formato de configuração — sinal: instalação falha após atualização — resposta: fixar versões e guardar cópia no servidor.
- Jogos de vários discos ou formatos compactados (CHD, m3u) não abrem — sinal: emulador reclama de arquivo faltando — resposta: baixar o conjunto inteiro e testar por sistema.
- Metadados (IGDB/ScreenScraper) exigem chave e têm limite de uso — sinal: erro de cota — resposta: cache local dos metadados.
- Saves em conflito entre dois PCs — sinal: dois saves alterados desde a última sincronização — resposta: guardar as duas versões e perguntar qual manter.

Decisões necessárias:
- Nome do projeto — opções: Retro Hub (provisório) / outro — decide: o proprietário — bloqueia: criar o repositório.
- Quais emuladores e sistemas entram no MVP — opções: SNES+GBA+PS1 / outros — decide: o proprietário — bloqueia: primeiro entregável.
- Tecnologia do cliente Windows — opções: Tauri (Rust + web) / Rust nativo — decide: o proprietário — bloqueia: primeiro entregável.
- Fonte de metadados — opções: IGDB / ScreenScraper — decide: o proprietário — bloqueia: capas e metadados.

Responsáveis: todos os itens → não atribuído (a definir após aprovação).

Suposições:
- ROMs são do próprio proprietário e ficam no servidor dele.
- O cliente tem rede estável até o servidor.
- Backend em Rust, cliente nativo Windows e painel web (pedido do proprietário).
- Uso pessoal no início.
