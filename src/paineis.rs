//! Trilho da esquerda (Explorador, Buscar, Git, Agente), os painéis de busca e de Git e o menu do topo.
use crate::config::Tema;
use crate::*;
use pelicano::{column, row, stack};

pub const LARGURA_TRILHO: f32 = 44.0;
/// O que os painéis tentam deixar para o editor.
const EDITOR_MINIMO: f32 = 380.0;
const MAX_ACHADOS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lado {
    Explorador,
    Buscar,
    Git,
}

#[derive(Debug, Clone)]
pub struct Achado {
    pub caminho: PathBuf,
    /// Começa em 0.
    pub linha: usize,
    pub texto: String,
}

/// Todos os arquivos da pasta (sem as pastas ignoradas): os de cada pasta em ordem, depois as pastas dela.
pub fn arquivos(raiz: &Path) -> Vec<PathBuf> {
    // shortcut: teto fixo para pasta gigante; índice em disco se um projeto real passar disso.
    const MAX_ARQUIVOS: usize = 50_000;
    let mut v = Vec::new();
    let mut pilha = vec![raiz.to_path_buf()];
    while let Some(pasta) = pilha.pop() {
        let Ok(itens) = std::fs::read_dir(&pasta) else {
            continue;
        };
        let mut itens: Vec<_> = itens
            .flatten()
            .filter(|e| !arvore::ignorada(&e.file_name().to_string_lossy()))
            .map(|e| {
                // O tipo já vem com a listagem: só o atalho (symlink) pede outra ida ao disco.
                let e_pasta = match e.file_type() {
                    Ok(t) if !t.is_symlink() => t.is_dir(),
                    _ => e.path().is_dir(),
                };
                (e.file_name(), e_pasta)
            })
            .collect();
        itens.sort_unstable();
        let desta = pilha.len();
        for (nome, e_pasta) in itens {
            if e_pasta {
                pilha.push(pasta.join(nome));
            } else if v.len() < MAX_ARQUIVOS {
                v.push(pasta.join(nome));
            } else {
                return v;
            }
        }
        pilha[desta..].reverse();
    }
    v
}

/// Procura `termo` (sem diferenciar maiúsculas) nos arquivos de texto da pasta.
pub fn buscar(raiz: &Path, termo: &str) -> Vec<Achado> {
    let termo = termo.to_lowercase();
    let mut achados = Vec::new();
    for p in arquivos(raiz) {
        // Arquivo grande ou binário não entra.
        if p.metadata().map_or(true, |m| m.len() > 2_000_000) {
            continue;
        }
        let Ok(texto) = std::fs::read_to_string(&p) else {
            continue;
        };
        for (i, l) in texto.lines().enumerate() {
            if l.to_lowercase().contains(&termo) {
                achados.push(Achado {
                    caminho: p.clone(),
                    linha: i,
                    texto: l.trim().chars().take(160).collect(),
                });
                if achados.len() >= MAX_ACHADOS {
                    return achados;
                }
            }
        }
    }
    achados
}

/// `git status --porcelain`: (sigla, caminho).
/// Uma linha do `git log --graph`: o desenho dos ramos e, se for commit, os dados dele.
#[derive(Debug, Clone)]
pub struct LinhaGrafo {
    pub grafo: String,
    pub commit: Option<Commit>,
}

#[derive(Debug, Clone)]
pub struct Commit {
    pub hash: String,
    pub refs: Vec<String>,
    pub assunto: String,
    pub autor: String,
    pub quando: String,
}

#[derive(Debug, Clone)]
pub struct EstadoGit {
    /// No índice (`git add`): vão no próximo commit.
    pub preparadas: Vec<(String, PathBuf)>,
    /// Na pasta e ainda não preparadas (as novas aparecem com "U").
    pub mudancas: Vec<(String, PathBuf)>,
    pub grafo: Vec<LinhaGrafo>,
}

/// Separa a saída de `git log --graph --format=%x01%h%x09%D%x09%s%x09%an%x09%ar`.
fn ler_grafo(saida: &str) -> Vec<LinhaGrafo> {
    saida
        .lines()
        .map(|l| match l.split_once('\u{1}') {
            Some((grafo, resto)) => {
                let mut c = resto.split('\t');
                let mut campo = || c.next().unwrap_or_default().to_string();
                let hash = campo();
                let refs = campo();
                LinhaGrafo {
                    grafo: grafo.trim_end().to_string(),
                    commit: Some(Commit {
                        hash,
                        refs: refs
                            .split(", ")
                            .filter(|r| !r.is_empty())
                            .map(String::from)
                            .collect(),
                        assunto: campo(),
                        autor: campo(),
                        quando: campo(),
                    }),
                }
            }
            None => LinhaGrafo {
                grafo: l.trim_end().to_string(),
                commit: None,
            },
        })
        .collect()
}

/// Mudanças (`git status`) e os últimos commits de todos os ramos com o desenho do grafo.
pub async fn status_git(raiz: PathBuf) -> Result<EstadoGit, String> {
    let (preparadas, mudancas) = mudancas_git(&raiz).await?;
    let log = crate::sistema::comando("git")
        .args([
            "log",
            "--graph",
            "--all",
            "-n",
            "200",
            "--color=never",
            "--format=%x01%h%x09%D%x09%s%x09%an%x09%ar",
        ])
        .current_dir(&raiz)
        .output()
        .await
        .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    // Repositório sem commit ainda: o log falha, e o grafo fica vazio.
    let grafo = if log.status.success() {
        ler_grafo(&String::from_utf8_lossy(&log.stdout))
    } else {
        Vec::new()
    };
    Ok(EstadoGit {
        preparadas,
        mudancas,
        grafo,
    })
}

/// Prepara tudo e faz o commit; a mensagem vai como argumento, sem passar por shell.
/// Faz o commit; `tudo` prepara a pasta inteira antes (sem nada preparado, é o que se espera).
pub async fn commit(raiz: PathBuf, mensagem: String, tudo: bool) -> Result<(), String> {
    let mut passos = vec![vec!["commit", "-m", &mensagem]];
    if tudo {
        passos.insert(0, vec!["add", "-A"]);
    }
    for args in passos {
        let s = crate::sistema::comando("git")
            .args(&args)
            .current_dir(&raiz)
            .output()
            .await
            .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
        if !s.status.success() {
            let erro = String::from_utf8_lossy(&s.stderr);
            let saida = String::from_utf8_lossy(&s.stdout);
            let texto = if erro.trim().is_empty() { saida } else { erro };
            return Err(format!("git {}: {}", args[0], texto.trim()));
        }
    }
    Ok(())
}

/// Uma linha da diferença: `tipo` é '+', '-', ' ' ou '@' (começo de trecho).
#[derive(Debug, Clone)]
pub struct LinhaDiff {
    pub tipo: char,
    pub antes: Option<usize>,
    pub depois: Option<usize>,
    pub texto: String,
}

#[derive(Debug, Clone)]
pub struct Diff {
    pub caminho: PathBuf,
    /// Hash do commit mostrado; `None` é a mudança ainda não commitada.
    pub commit: Option<String>,
    pub linhas: Vec<LinhaDiff>,
}

/// Diferença do arquivo contra o último commit; arquivo novo (ou repositório sem commit) aparece todo como adicionado.
pub async fn diff_git(raiz: PathBuf, caminho: PathBuf) -> Result<Diff, String> {
    let rodar = |args: Vec<&std::ffi::OsStr>| {
        crate::sistema::comando("git")
            .args(args)
            .current_dir(&raiz)
            .output()
    };
    let saida = rodar(vec![
        "diff".as_ref(),
        "HEAD".as_ref(),
        "--".as_ref(),
        caminho.as_os_str(),
    ])
    .await
    .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    let mut texto = String::from_utf8_lossy(&saida.stdout).into_owned();
    if texto.trim().is_empty() && caminho.exists() {
        // `--no-index` sai com código 1 quando há diferença: o que vale é a saída.
        let novo = rodar(vec![
            "diff".as_ref(),
            "--no-index".as_ref(),
            "--".as_ref(),
            "/dev/null".as_ref(),
            caminho.as_os_str(),
        ])
        .await
        .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
        texto = String::from_utf8_lossy(&novo.stdout).into_owned();
    }
    Ok(Diff {
        caminho,
        commit: None,
        linhas: ler_diff(&texto),
    })
}

/// Diferença entre o arquivo no disco (antes) e o texto da aba (depois), para o conflito.
pub async fn diff_textos(caminho: PathBuf, meu: String) -> Result<Diff, String> {
    let temp = std::env::temp_dir().join(format!("feathercode-conflito-{}", std::process::id()));
    std::fs::write(&temp, meu).map_err(|e| format!("Não deu para comparar: {e}"))?;
    // `--no-index` sai com código 1 quando há diferença: o que vale é a saída.
    let saida = crate::sistema::comando("git")
        .args(["diff", "--no-index", "--"])
        .arg(&caminho)
        .arg(&temp)
        .output()
        .await;
    let _ = std::fs::remove_file(&temp);
    let saida = saida.map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    Ok(Diff {
        caminho,
        commit: Some("o disco (−) contra a sua aba (+)".into()),
        linhas: ler_diff(&String::from_utf8_lossy(&saida.stdout)),
    })
}

/// O que um commit mudou nesse arquivo (contra o primeiro pai, se for merge).
pub async fn diff_do_commit(raiz: PathBuf, hash: String, caminho: PathBuf) -> Result<Diff, String> {
    let saida = crate::sistema::comando("git")
        .args([
            "show",
            "--format=",
            "--diff-merges=first-parent",
            &hash,
            "--",
        ])
        .arg(&caminho)
        .current_dir(&raiz)
        .output()
        .await
        .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    if !saida.status.success() {
        return Err(String::from_utf8_lossy(&saida.stderr).trim().to_string());
    }
    Ok(Diff {
        caminho,
        commit: Some(hash),
        linhas: ler_diff(&String::from_utf8_lossy(&saida.stdout)),
    })
}

/// Arquivos mudados num commit, como em Mudanças: (sigla, caminho).
pub async fn arquivos_do_commit(
    raiz: PathBuf,
    hash: String,
) -> Result<(String, Vec<(String, PathBuf)>), String> {
    let saida = crate::sistema::comando("git")
        .args([
            "show",
            "--format=",
            "--name-status",
            "--diff-merges=first-parent",
            &hash,
        ])
        .current_dir(&raiz)
        .output()
        .await
        .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    if !saida.status.success() {
        return Err(String::from_utf8_lossy(&saida.stderr).trim().to_string());
    }
    let arquivos = ler_name_status(&String::from_utf8_lossy(&saida.stdout))
        .into_iter()
        .map(|(sigla, p)| (sigla, raiz.join(p)))
        .collect();
    Ok((hash, arquivos))
}

/// "M\tsrc/a.rs" e "R100\tvelho\tnovo": a sigla é a letra, o caminho é o último campo.
fn ler_name_status(s: &str) -> Vec<(String, String)> {
    s.lines()
        .filter_map(|l| {
            let sigla = l.get(..1)?.to_string();
            let caminho = l.rsplit('\t').next().filter(|_| l.contains('\t'))?;
            Some((sigla, caminho.to_string()))
        })
        .collect()
}

/// As linhas da diferença em pares (antes, depois) para a vista lado a lado: num trecho
/// mudado, as removidas ficam à esquerda e as novas à direita, na mesma altura; o lado que tem
/// menos linhas fica com `None` (a faixa hachurada). O começo de trecho ('@') vem nos dois lados.
pub fn lado_a_lado(linhas: &[LinhaDiff]) -> Vec<(Option<&LinhaDiff>, Option<&LinhaDiff>)> {
    let mut v = Vec::new();
    let (mut tiradas, mut postas): (Vec<&LinhaDiff>, Vec<&LinhaDiff>) = (Vec::new(), Vec::new());
    type Par<'a> = (Option<&'a LinhaDiff>, Option<&'a LinhaDiff>);
    fn despejar<'a>(v: &mut Vec<Par<'a>>, t: &mut Vec<&'a LinhaDiff>, p: &mut Vec<&'a LinhaDiff>) {
        for i in 0..t.len().max(p.len()) {
            v.push((t.get(i).copied(), p.get(i).copied()));
        }
        t.clear();
        p.clear();
    }
    for l in linhas {
        match l.tipo {
            // Removida depois de uma adicionada é outra mudança: fecha a anterior.
            '-' if !postas.is_empty() => {
                despejar(&mut v, &mut tiradas, &mut postas);
                tiradas.push(l);
            }
            '-' => tiradas.push(l),
            '+' => postas.push(l),
            _ => {
                despejar(&mut v, &mut tiradas, &mut postas);
                v.push((Some(l), Some(l)));
            }
        }
    }
    despejar(&mut v, &mut tiradas, &mut postas);
    v
}

fn ler_diff(s: &str) -> Vec<LinhaDiff> {
    let mut v = Vec::new();
    let (mut a, mut d) = (0, 0);
    let mut dentro = false;
    for l in s.lines() {
        if let Some(resto) = l.strip_prefix("@@ ") {
            // "@@ -12,5 +12,7 @@ fn x()": onde o trecho começa em cada lado.
            let mut partes = resto.split_whitespace();
            let num = |p: Option<&str>| {
                p.and_then(|p| p[1..].split(',').next()?.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            a = num(partes.next());
            d = num(partes.next());
            let contexto = resto.splitn(2, "@@").nth(1).unwrap_or("").trim();
            v.push(LinhaDiff {
                tipo: '@',
                antes: None,
                depois: None,
                texto: contexto.to_string(),
            });
            dentro = true;
            continue;
        }
        if !dentro || l.starts_with('\\') {
            continue;
        }
        let (tipo, texto) = l.split_at(l.len().min(1));
        let tipo = tipo.chars().next().unwrap_or(' ');
        let (antes, depois) = match tipo {
            '+' => (None, Some(d)),
            '-' => (Some(a), None),
            _ => (Some(a), Some(d)),
        };
        if tipo != '+' {
            a += 1;
        }
        if tipo != '-' {
            d += 1;
        }
        v.push(LinhaDiff {
            tipo,
            antes,
            depois,
            texto: texto.replace('\t', "    "),
        });
    }
    v
}

async fn mudancas_git(raiz: &Path) -> Result<(Vec<(String, PathBuf)>, Vec<(String, PathBuf)>), String> {
    let saida = crate::sistema::comando("git")
        .args(["status", "--porcelain=v1", "-uall"])
        .current_dir(raiz)
        .output()
        .await
        .map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    if !saida.status.success() {
        return Err(String::from_utf8_lossy(&saida.stderr).trim().to_string());
    }
    Ok(ler_status(&String::from_utf8_lossy(&saida.stdout), raiz))
}

/// "XY caminho": X é o índice (preparadas), Y a pasta (mudanças). "MM" aparece nas duas listas.
fn ler_status(s: &str, raiz: &Path) -> (Vec<(String, PathBuf)>, Vec<(String, PathBuf)>) {
    let (mut preparadas, mut mudancas) = (Vec::new(), Vec::new());
    for l in s.lines().filter(|l| l.len() > 3 && l.is_char_boundary(3)) {
        let caminho = l[3..].rsplit(" -> ").next().unwrap_or(&l[3..]).trim_matches('"');
        let caminho = raiz.join(caminho);
        let (x, y) = (l.as_bytes()[0] as char, l.as_bytes()[1] as char);
        if x == '?' {
            mudancas.push(("U".to_string(), caminho));
            continue;
        }
        if x != ' ' {
            preparadas.push((x.to_string(), caminho.clone()));
        }
        if y != ' ' {
            mudancas.push((y.to_string(), caminho));
        }
    }
    (preparadas, mudancas)
}

/// Prepara (`git add`) ou tira da preparação um arquivo, ou todos com `None`.
pub async fn preparar(raiz: PathBuf, caminho: Option<PathBuf>, sim: bool) -> Result<(), String> {
    let rodar = |args: Vec<std::ffi::OsString>| {
        crate::sistema::comando("git").args(args).current_dir(&raiz).output()
    };
    let alvo: std::ffi::OsString = caminho.map_or_else(|| ".".into(), |c| c.into_os_string());
    let r = if sim {
        rodar(vec!["add".into(), "-A".into(), "--".into(), alvo]).await
    } else {
        let r = rodar(vec!["restore".into(), "--staged".into(), "--".into(), alvo.clone()]).await;
        match r {
            Ok(s) if s.status.success() => Ok(s),
            // Repositório sem commit ainda: não há HEAD para voltar, então tira do índice.
            _ => rodar(vec!["rm".into(), "-r".into(), "--cached".into(), "-q".into(), "--".into(), alvo]).await,
        }
    };
    let s = r.map_err(|e| format!("Não deu para rodar o git: {e}"))?;
    if s.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&s.stderr).trim().to_string())
    }
}

// Ícones do trilho (Tabler, MIT): o catálogo da feather-ui não tem estes. A cor vem do estilo.
const ICONE_ARQUIVOS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3v4a1 1 0 0 0 1 1h4"/><path d="M18 17h-7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4l5 5v7a2 2 0 0 1-2 2z"/><path d="M16 17v2a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h2"/></svg>"##;
const ICONE_BUSCA: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="7"/><path d="M21 21l-6-6"/></svg>"##;
const ICONE_GIT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="7" cy="18" r="2"/><circle cx="7" cy="6" r="2"/><circle cx="17" cy="6" r="2"/><path d="M7 8v8"/><path d="M9 18h6a2 2 0 0 0 2-2v-5"/><path d="M14 14l3-3 3 3"/></svg>"##;
const ICONE_AGENTE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M16 18a2 2 0 0 1 2 2a2 2 0 0 1 2-2a2 2 0 0 1-2-2a2 2 0 0 1-2 2zm0-12a2 2 0 0 1 2 2a2 2 0 0 1 2-2a2 2 0 0 1-2-2a2 2 0 0 1-2 2zm-7 12a6 6 0 0 1 6-6a6 6 0 0 1-6-6a6 6 0 0 1-6 6a6 6 0 0 1 6 6z"/></svg>"##;

/// Itens de cada menu do topo: (rótulo, atalho, mensagem, marcado).
type Item = (&'static str, &'static str, Msg, bool);

pub const MENUS: [(&str, f32); 4] = [
    ("Arquivo", 62.0),
    ("Exibir", 54.0),
    ("Terminal", 66.0),
    ("Agente", 58.0),
];
/// Largura da pena antes dos menus.
pub const LARGURA_MARCA: f32 = 30.0;


const ICONE_ARQUIVO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3v4a1 1 0 0 0 1 1h4"/><path d="M17 21H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h7l5 5v11a2 2 0 0 1-2 2z"/></svg>"##;

/// Cor do ícone pelo tipo do arquivo, como os editores fazem: dá para achar o `.rs` de olho.
fn cor_do_tipo(caminho: &Path) -> Color {
    let nome = caminho
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ext = caminho
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let hex = match (nome.as_str(), ext.as_str()) {
        (n, _) if n.starts_with(".env") => 0xd6a428,
        (".gitignore" | ".gitattributes" | ".gitmodules", _) => 0xe0603c,
        ("license" | "licence" | "license.md" | "license.txt", _) => 0xc9a227,
        (n, _) if n.ends_with(".lock") || n == "package-lock.json" => 0x8a8f98,
        (_, "rs") => 0xde8a5a,
        (_, "py" | "pyi") => 0x4b8bbe,
        (_, "js" | "mjs" | "cjs" | "jsx") => 0xe8c547,
        (_, "ts" | "tsx") => 0x3a7bd5,
        (_, "md" | "markdown") => 0x5aa0e0,
        (_, "json" | "toml" | "yaml" | "yml" | "ini" | "cfg") => 0x9c7ad6,
        (_, "html" | "htm" | "xml" | "svg") => 0xe06b3c,
        (_, "css" | "scss" | "sass" | "less") => 0x4aa3df,
        (_, "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd") => 0x6cbf5f,
        (_, "c" | "h" | "cpp" | "hpp" | "cc" | "cs") => 0x5d8fd6,
        (_, "go") => 0x46b8d6,
        (_, "java" | "kt") => 0xd57a3a,
        (_, "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico") => 0x4fae86,
        (_, "sql" | "db" | "sqlite") => 0xcf8fc4,
        _ => return COR_TEXTO_MUTED(),
    };
    let canal = |s: u32| ((hex >> s) & 0xff) as f32 / 255.0;
    Color::rgb(canal(16), canal(8), canal(0))
}

/// Ícone da árvore: pasta (aberta ou não, `Some`) ou arquivo colorido pelo tipo (`None`).
pub fn icone_arquivo<'a>(caminho: &Path, pasta: Option<bool>) -> Element<'a, Msg> {
    match pasta {
        Some(aberta) => icone_traco(if aberta { "folder-open" } else { "folder" }, 14.0).into(),
        None => icone_svg(ICONE_ARQUIVO, 14.0, cor_do_tipo(caminho)),
    }
}

/// Ícone do trilho na cor pedida; sem o SVG, fica o espaço dele.
fn icone_svg<'a>(fonte: &str, tamanho: f32, cor: Color) -> Element<'a, Msg> {
    match pelicano::Svg::from_bytes(fonte.as_bytes()) {
        Some(s) => pelicano::svg(s)
            .width(tamanho)
            .height(tamanho)
            .color(cor)
            .into(),
        None => Space::new(tamanho, tamanho).into(),
    }
}

impl Code {
    pub(crate) fn trilho_view(&self) -> Element<'_, Msg> {
        // Como a barra de atividades do VS Code: ícone em traço, o ativo em cor de destaque
        // com um filete à esquerda; nada de caixa preenchida.
        let botao = |icone: &'static str,
                     dica: &'static str,
                     ativo: bool,
                     msg: Msg|
         -> Element<'static, Msg> {
            // shortcut: o ícone não clareia no hover (o svg do pelicano não sabe do botão); o fundo clareia.
            let b = button(
                container(icone_svg(
                    icone,
                    22.0,
                    if ativo {
                        COR_AZUL_ACENTO()
                    } else {
                        COR_TEXTO_MUTED()
                    },
                ))
                .center()
                .width(Length::FILL)
                .height(Length::FILL),
            )
            .on_press(msg)
            .width(Length::FILL)
            .height(44.0)
            .padding(0)
            .style(|_, s| item_lista(false, s, 5.0));
            let filete = container(Space::new(2.0, 24.0)).style(move |_| {
                Style::default()
                    .background(if ativo {
                        COR_AZUL_ACENTO()
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(Border::rounded(1.0))
            });
            tooltip(
                row![filete, b].align(Align::Center),
                dica,
                TooltipPosition::Right,
            )
            .padding([4, 8])
            .style(tema::estilo_dica)
            .into()
        };
        let lado = self.lado;
        column![
            botao(
                ICONE_ARQUIVOS,
                "Explorador  Ctrl+B",
                lado == Some(Lado::Explorador),
                Msg::Lado(Lado::Explorador)
            ),
            botao(
                ICONE_BUSCA,
                "Buscar nos arquivos  Ctrl+Shift+F",
                lado == Some(Lado::Buscar),
                Msg::Lado(Lado::Buscar)
            ),
            botao(
                ICONE_GIT,
                "Git",
                lado == Some(Lado::Git),
                Msg::Lado(Lado::Git)
            ),
            botao(
                ICONE_AGENTE,
                "Painel do agente",
                self.agente_aberto,
                Msg::AlternarAgente
            ),
            Space::new(0.0, Length::FILL),
            tooltip(
                button(
                    container(icone_traco("settings", 22.0))
                        .center()
                        .width(Length::FILL)
                        .height(Length::FILL)
                )
                .on_press(Msg::Configuracoes(Some(0)))
                .width(Length::FILL)
                .height(44.0)
                .padding(0)
                .style(|_, s| item_lista(false, s, 5.0)),
                "Configurações  Ctrl+,",
                TooltipPosition::Right,
            )
            .padding([4, 8])
            .style(tema::estilo_dica),
        ]
        .padding([4, 0])
        .width(LARGURA_TRILHO)
        .height(Length::FILL)
        .into()
    }

    /// O painel ao lado do trilho, conforme o botão escolhido.
    /// O Git é mais largo: as mensagens dos commits precisam de espaço. Depois de arrastar, vale a escolhida.
    pub(crate) fn largura_lado(&self) -> f32 {
        self.larguras().0
    }

    /// (painel do lado, agente). Em janela estreita os dois cedem, o agente primeiro, para o editor não virar uma tira.
    pub(crate) fn larguras(&self) -> (f32, f32) {
        let lado = match (self.lado, self.largura_lado) {
            (None, _) => 0.0,
            (Some(_), Some(l)) => l,
            (Some(Lado::Git), None) => 360.0,
            (Some(_), None) => LARGURA_ARVORE,
        };
        let vaos = VAO * (1.0 + f32::from(u8::from(self.lado.is_some())) + f32::from(u8::from(self.agente_aberto)));
        let agente = if self.agente_aberto { self.largura_agente } else { 0.0 };
        let falta = (EDITOR_MINIMO - (self.tamanho.width - LARGURA_TRILHO - vaos - lado - agente)).max(0.0);
        let do_agente = falta.min((agente - 280.0).max(0.0));
        let menor_lado = if self.lado == Some(Lado::Git) { 260.0 } else { 200.0 };
        let do_lado = (falta - do_agente).min((lado - menor_lado).max(0.0));
        (lado - do_lado, agente - do_agente)
    }

    pub(crate) fn lado_view(&self) -> Option<Element<'_, Msg>> {
        let corpo = match self.lado? {
            Lado::Explorador => return Some(self.arvore_view()),
            Lado::Buscar => self.busca_view(),
            Lado::Git => self.git_view(),
        };
        Some(
            container(corpo)
                .width(self.largura_lado())
                .height(Length::FILL)
                .style(|_| fundo(COR_PAINEL_FAIXA()))
                .into(),
        )
    }

    fn busca_view(&self) -> Element<'_, Msg> {
        let campo = text_input("Buscar nos arquivos", self.busca.as_str())
            .id("busca")
            .on_input(Msg::Busca)
            .on_submit(Msg::BuscarAgora)
            .size(13)
            .padding([6, 8])
            .style(campo(COR_PAINEL()));
        let resumo = if self.buscando {
            "Procurando…".to_string()
        } else if let Some(a) = &self.achados {
            match a.len() {
                0 => "Nada encontrado.".into(),
                n if n >= MAX_ACHADOS => {
                    format!("Mais de {MAX_ACHADOS} resultados; mostrando os primeiros.")
                }
                n => format!("{n} resultado(s)"),
            }
        } else {
            "Enter para buscar.".into()
        };
        let mut lista = column![].width(Length::FILL);
        let mut ultimo: Option<&Path> = None;
        for a in self.achados.iter().flatten() {
            if ultimo != Some(a.caminho.as_path()) {
                ultimo = Some(a.caminho.as_path());
                lista = lista.push(
                    container(
                        text(self.relativo(&a.caminho).display().to_string())
                            .size(12)
                            .font(NEGRITO),
                    )
                    .padding(Padding {
                        top: 8.0,
                        right: 12.0,
                        bottom: 2.0,
                        left: 12.0,
                    }),
                );
            }
            let linha = row![
                text(format!("{}", a.linha + 1))
                    .font(MONO)
                    .size(11)
                    .color(COR_TEXTO_MUTED())
                    .width(34.0),
                text(a.texto.as_str()).font(MONO).size(11).no_wrap()
            ]
            .spacing(4)
            .width(Length::FILL);
            lista = lista.push(
                button(linha)
                    .on_press(Msg::IrPara(a.caminho.clone(), a.linha))
                    .width(Length::FILL)
                    .padding([2, 12])
                    .style(|_, s| item_lista(false, s, 0.0)),
            );
        }
        column![
            container(
                column![
                    titulo_lado("BUSCAR"),
                    campo,
                    text(resumo).size(11).color(COR_TEXTO_MUTED())
                ]
                .spacing(8)
            )
            .padding([10, 12])
            .width(Length::FILL),
            rolagem(lista).height(Length::FILL)
        ]
        .into()
    }

    fn git_view(&self) -> Element<'_, Msg> {
        let topo = row![
            titulo_lado("GIT"),
            horizontal_space(),
            botao_git("Pull", "pull"),
            botao_git("Push", "push"),
            botao_git("Fetch", "fetch --all --prune"),
            botao_icone("refresh", Msg::GitAtualizar)
        ]
        .spacing(2)
        .align(Align::Center);
        let ramo = text(
            self.ramo
                .as_deref()
                .map_or("Sem repositório Git".into(), |r| format!("Ramo {r}")),
        )
        .size(12)
        .color(COR_TEXTO_MUTED());
        let corpo: Element<Msg> = match &self.git {
            None => container(text("Lendo…").size(12).color(COR_TEXTO_MUTED())).padding([0, 12]).into(),
            Some(Err(e)) => container(text(e.as_str()).size(12).color(COR_ERRO()))
                .padding([0, 12])
                .into(),
            Some(Ok(g)) => {
                let mensagem = text_input("Mensagem do commit", self.mensagem_commit.as_str())
                    .on_input(Msg::MensagemCommit)
                    .on_submit(Msg::Commit)
                    .size(13)
                    .padding([6, 8])
                    .style(campo(COR_PAINEL()));
                let algo = !g.mudancas.is_empty() || !g.preparadas.is_empty();
                let pode = algo && !self.mensagem_commit.trim().is_empty();
                let rotulo = match g.preparadas.len() {
                    0 => "Commit".to_string(),
                    n => format!("Commit ({n})"),
                };
                let commit = button(
                    container(text(rotulo).size(12).font(NEGRITO).color(COR_PAINEL()))
                        .width(Length::FILL)
                        .align_x(Align::Center),
                )
                .on_press_maybe(pode.then_some(Msg::Commit))
                .width(Length::FILL)
                .padding([5, 8])
                .style(move |_, s| {
                    Style::default()
                        .background(if pode && matches!(s, Status::Hovered) {
                            COR_AZUL_ACENTO().alpha(0.85)
                        } else if pode {
                            COR_AZUL_ACENTO()
                        } else {
                            COR_BORDA()
                        })
                        .border(Border::rounded(6.0))
                });
                let gerar = button(
                    text(if self.titulo_pendente.is_some() {
                        "Gerando…"
                    } else {
                        "Título com IA"
                    })
                    .size(12),
                )
                .on_press_maybe(
                    (self.titulo_pendente.is_none() && algo)
                        .then_some(Msg::GerarTituloCommit),
                )
                .padding([5, 8])
                .style(|_, s| item_lista(false, s, 5.0));
                // A seta abre o menu onde clicou: Commit e Push, Commit de tudo.
                let seta = tooltip(
                    ao_clicar(
                        container(icone_traco("chevron-down", 13.0))
                            .padding([6, 6])
                            .style(|_| fundo(COR_HOVER()).border(Border::rounded(5.0))),
                        |p| Msg::MenuContexto(Some((p, Alvo::Commit))),
                    ),
                    "Mais opções de commit",
                    TooltipPosition::Bottom,
                )
                .style(tema::estilo_dica);
                let mut c = column![
                    container(column![mensagem, row![commit, seta, gerar].spacing(6).align(Align::Center)].spacing(6))
                        .padding([4, 12])
                        .width(Length::FILL),
                    Space::new(0.0, 6.0),
                ]
                .width(Length::FILL);
                if !g.preparadas.is_empty() {
                    c = c.push(subtitulo_com_acao(
                        format!("Preparadas ({})", g.preparadas.len()),
                        "− todas",
                        Msg::Preparar(None, false),
                    ));
                    for (sigla, p) in &g.preparadas {
                        c = c.push(self.linha_mudanca(
                            sigla,
                            p,
                            Msg::VerDiff(p.clone()),
                            12.0,
                            Some(("−", Msg::Preparar(Some(p.clone()), false))),
                        ));
                    }
                    c = c.push(Space::new(0.0, 6.0));
                }
                c = c.push(if g.mudancas.is_empty() {
                    subtitulo_git("Mudanças (0)".into())
                } else {
                    subtitulo_com_acao(
                        format!("Mudanças ({})", g.mudancas.len()),
                        "+ todas",
                        Msg::Preparar(None, true),
                    )
                });
                if g.mudancas.is_empty() && g.preparadas.is_empty() {
                    c = c.push(
                        container(
                            text("Nada mudou desde o último commit.")
                                .size(12)
                                .color(COR_TEXTO_MUTED()),
                        )
                        .padding([2, 12]),
                    );
                }
                for (sigla, p) in &g.mudancas {
                    c = c.push(self.linha_mudanca(
                        sigla,
                        p,
                        Msg::VerDiff(p.clone()),
                        12.0,
                        Some(("+", Msg::Preparar(Some(p.clone()), true))),
                    ));
                }
                c = c
                    .push(Space::new(0.0, 10.0))
                    .push(subtitulo_git("Gráfico".into()));
                for l in &g.grafo {
                    let aberto = self
                        .commit_aberto
                        .as_ref()
                        .filter(|(h, _)| l.commit.as_ref().is_some_and(|c| &c.hash == h));
                    c = c.push(linha_grafo(l, aberto.is_some()));
                    if let Some((hash, arquivos)) = aberto {
                        for (sigla, p) in arquivos {
                            c = c.push(self.linha_mudanca(
                                sigla,
                                p,
                                Msg::VerDiffCommit(hash.clone(), p.clone()),
                                30.0,
                                None,
                            ));
                        }
                    }
                }
                rolagem(c).height(Length::FILL).into()
            }
        };
        column![
            container(column![topo, ramo].spacing(6))
                .padding([10, 12])
                .width(Length::FILL),
            corpo
        ]
        .into()
    }

    fn itens_menu(&self, i: usize) -> Vec<Item> {
        match i {
            // Na página inicial não há pasta aberta: só o que funciona sem ela.
            0 if self.inicio => vec![
                ("Novo arquivo…", "Ctrl+N", Msg::NovoArquivo, false),
                ("Abrir pasta…", "Ctrl+O", Msg::AbrirPasta, false),
                (
                    "Abrir arquivo…",
                    "Ctrl+Shift+O",
                    Msg::EscolherArquivo,
                    false,
                ),
            ],
            0 => {
                let mut v = vec![
                    ("Novo arquivo…", "Ctrl+N", Msg::NovoArquivo, false),
                    ("Abrir pasta…", "Ctrl+O", Msg::AbrirPasta, false),
                    (
                        "Abrir arquivo…",
                        "Ctrl+Shift+O",
                        Msg::EscolherArquivo,
                        false,
                    ),
                ];
                if !self.abas.is_empty() {
                    v.push(("Salvar", "Ctrl+S", Msg::Salvar, false));
                    v.push(("Salvar tudo", "Ctrl+Shift+S", Msg::SalvarTudo, false));
                    v.push(("Fechar aba", "", Msg::FecharAba(self.ativa), false));
                    v.push(("Localizar", "§|Ctrl+F", Msg::AbrirBarra(false, false), false));
                    v.push(("Substituir", "Ctrl+H", Msg::AbrirBarra(false, true), false));
                    v.push(("Ir para a linha", "Ctrl+G", Msg::AbrirBarra(true, false), false));
                }
                v.push((
                    "Salvar sozinho",
                    "§",
                    Msg::AlternarSalvarSozinho,
                    self.config.salvar_sozinho,
                ));
                v.push(("Início", "", Msg::IrInicio, false));
                v
            }
            1 => {
                let mut v = if self.inicio {
                    Vec::new()
                } else {
                    vec![
                        (
                            "Explorador",
                            "Ctrl+Shift+E",
                            Msg::Lado(Lado::Explorador),
                            self.lado == Some(Lado::Explorador),
                        ),
                        (
                            "Buscar nos arquivos",
                            "Ctrl+Shift+F",
                            Msg::Lado(Lado::Buscar),
                            self.lado == Some(Lado::Buscar),
                        ),
                        (
                            "Git",
                            "Ctrl+Shift+G",
                            Msg::Lado(Lado::Git),
                            self.lado == Some(Lado::Git),
                        ),
                        (
                            "Terminal",
                            "Ctrl+J",
                            Msg::AlternarTerminal,
                            self.terminal_aberto,
                        ),
                        (
                            "Painel do agente",
                            "",
                            Msg::AlternarAgente,
                            self.agente_aberto,
                        ),
                        if self.dividido {
                            ("Juntar o editor", "", Msg::Juntar, false)
                        } else {
                            ("Dividir o editor", "Ctrl+\\", Msg::Dividir, false)
                        },
                    ]
                };
                if !self.inicio {
                    v.push((
                        "Mostrar espaços e tabs",
                        "",
                        Msg::AlternarInvisiveis,
                        self.config.mostrar_invisiveis,
                    ));
                    v.push((
                        "Linhas alternadas no editor",
                        "",
                        Msg::AlternarLinhas,
                        self.config.linhas_alternadas,
                    ));
                }
                v.push((
                    "Configurações…",
                    "Ctrl+,",
                    Msg::Configuracoes(Some(0)),
                    false,
                ));
                for (n, (nome, t)) in [
                    ("Escuro", Tema::Escuro),
                    ("Claro", Tema::Claro),
                    ("Igual ao sistema", Tema::Sistema),
                ]
                .into_iter()
                .enumerate()
                {
                    v.push((
                        nome,
                        if n == 0 { "§Tema da janela" } else { "" },
                        Msg::Ini(inicio::Ini::Tema(t)),
                        self.config.tema == t,
                    ));
                }
                for (n, t) in Highlight::ALL.iter().enumerate() {
                    v.push((
                        nome_tema(*t),
                        if n == 0 { "§Cores do código" } else { "" },
                        Msg::TemaCodigo(n),
                        self.tema_codigo() == *t,
                    ));
                }
                v
            }
            2 => vec![
                ("Rodar projeto", "F5", Msg::RodarProjeto, false),
                ("Novo terminal", "", Msg::NovoTerminal, false),
                ("Ir para o terminal", "Ctrl+`", Msg::FocarTerminal, false),
            ],
            _ => {
                let mut v = vec![("Nova conversa", "", Msg::NovaConversa, false)];
                if self.chat.ocupado {
                    v.push(("Parar resposta", "Esc", Msg::Parar, false));
                }
                v
            }
        }
    }

    pub(crate) fn menus_view(&self) -> Element<'_, Msg> {
        // Na página inicial só Arquivo e Exibir: Terminal e Agente pedem uma pasta aberta.
        let n = if self.inicio { 2 } else { MENUS.len() };
        let botoes = MENUS
            .iter()
            .take(n)
            .enumerate()
            .map(|(i, (nome, largura))| {
                let aberto = self.menu == Some(i);
                button(
                    container(text(*nome).size(12).color(if aberto {
                        COR_TEXTO()
                    } else {
                        COR_TEXTO_MUTED()
                    }))
                    .width(Length::FILL)
                    .align_x(Align::Center),
                )
                .on_press(Msg::Menu(if aberto { None } else { Some(i) }))
                .width(*largura)
                .padding([4, 0])
                .style(move |_, s| {
                    let estilo = Style::default().border(Border::rounded(5.0));
                    if aberto || matches!(s, Status::Hovered) {
                        estilo.background(COR_HOVER())
                    } else {
                        estilo
                    }
                })
                .into()
            });
        row(botoes).into()
    }

    /// Camada por cima da janela com o menu aberto; clicar fora fecha.
    pub(crate) fn menu_aberto_view(&self) -> Option<Element<'_, Msg>> {
        let i = self.menu?;
        let x = 12.0 + LARGURA_MARCA + MENUS[..i].iter().map(|m| m.1).sum::<f32>();
        Some(menu_flutuante(
            self.itens_menu(i),
            Point::new(x, cromo::BARRA_ALTURA),
            self.tamanho.height,
            Msg::Menu(None),
        ))
    }

    /// Menu do botão direito (editor, árvore ou aba): o mesmo visual do menu do topo, aberto onde clicou.
    pub(crate) fn menu_contexto_view(&self) -> Option<Element<'_, Msg>> {
        let (p, alvo) = self.contexto.as_ref()?;
        let itens = match alvo {
            Alvo::Editor => self.itens_editor()?,
            Alvo::Arvore(caminho, pasta) => self.itens_arvore(caminho, *pasta),
            Alvo::Aba(i) => self.itens_aba(*i)?,
            Alvo::Commit => self.itens_commit()?,
        };
        // O menu não pode sair da janela: perto da borda, abre para o lado de dentro.
        let altura = itens.len() as f32 * 28.0 + 24.0;
        let x = p.x.min(self.tamanho.width - LARGURA_MENU - 8.0).max(0.0);
        let y = p.y.min(self.tamanho.height - altura - 8.0).max(0.0);
        Some(menu_flutuante(itens, Point::new(x, y), self.tamanho.height, Msg::MenuContexto(None)))
    }

    fn itens_editor(&self) -> Option<Vec<Item>> {
        let aba = self.aba()?;
        let selecao = aba.conteudo.selection().is_some_and(|s| !s.is_empty());
        let mut itens: Vec<Item> = Vec::new();
        if selecao {
            itens.push(("Recortar", "Ctrl+X", Msg::Recortar, false));
            itens.push(("Copiar", "Ctrl+C", Msg::CopiarSelecao, false));
        }
        itens.push(("Colar", "Ctrl+V", Msg::Colar, false));
        itens.push(("Comentar linha", "§|Ctrl+/", Msg::Comentar, false));
        itens.push(("Localizar", "Ctrl+F", Msg::AbrirBarra(false, false), false));
        itens.push(("Ir para a linha", "Ctrl+G", Msg::AbrirBarra(true, false), false));
        if selecao {
            itens.push(("Rodar seleção no terminal", "§", Msg::RodarSelecao, false));
        }
        itens.push((
            if selecao {
                "Mandar seleção ao agente"
            } else {
                "Mandar linha ao agente"
            },
            if selecao { "" } else { "§" },
            Msg::MandarTrecho,
            false,
        ));
        Some(itens)
    }

    fn itens_arvore(&self, caminho: &Path, pasta: bool) -> Vec<Item> {
        let c = caminho.to_path_buf();
        let mut itens: Vec<Item> = Vec::new();
        if pasta {
            itens.push(("Novo arquivo…", "", Msg::PedirNome(PedirNome::NovoArquivo(c.clone())), false));
            itens.push(("Nova pasta…", "", Msg::PedirNome(PedirNome::NovaPasta(c.clone())), false));
            itens.push(("Abrir no terminal", "", Msg::AbrirTerminalEm(c.clone()), false));
        } else {
            itens.push(("Abrir", "", Msg::AbrirArquivo(c.clone()), false));
            let mudou = matches!(&self.git, Some(Ok(g))
                if g.mudancas.iter().chain(&g.preparadas).any(|(_, p)| *p == c));
            if mudou {
                itens.push(("Ver alterações", "", Msg::VerDiff(c.clone()), false));
            }
        }
        itens.push(("Copiar caminho", "§", Msg::CopiarCaminho(c.clone(), false), false));
        itens.push(("Copiar caminho relativo", "", Msg::CopiarCaminho(c.clone(), true), false));
        itens.push(("Renomear…", "§", Msg::PedirNome(PedirNome::Renomear(c.clone())), false));
        itens.push(("Excluir…", "", Msg::Excluir(c), false));
        itens
    }

    fn itens_commit(&self) -> Option<Vec<Item>> {
        let Some(Ok(g)) = &self.git else { return None };
        let mut v: Vec<Item> = vec![(
            if g.preparadas.is_empty() {
                "Commit"
            } else {
                "Commit das preparadas"
            },
            "Enter",
            Msg::Commit,
            false,
        )];
        v.push(("Commit e Push", "", Msg::CommitEPush, false));
        if !g.preparadas.is_empty() {
            v.push(("Commit de tudo", "§", Msg::CommitTudo, false));
        }
        Some(v)
    }

    fn itens_aba(&self, i: usize) -> Option<Vec<Item>> {
        let aba = self.abas.get(i)?;
        // Só as abas do lado com o foco (o clique no outro lado já trouxe o foco para cá).
        let todas: Vec<usize> = (0..self.abas.len())
            .filter(|&j| self.abas[j].grupos & self.bit() != 0)
            .collect();
        let outras: Vec<usize> = todas.iter().copied().filter(|&j| j != i).collect();
        Some(vec![
            ("Fechar", "", Msg::FecharAba(i), false),
            ("Fechar as outras", "", Msg::FecharAbas(outras), false),
            ("Fechar todas", "", Msg::FecharAbas(todas), false),
            ("Copiar caminho", "§", Msg::CopiarCaminho(aba.caminho.clone(), false), false),
            ("Copiar caminho relativo", "", Msg::CopiarCaminho(aba.caminho.clone(), true), false),
        ])
    }
}

const LARGURA_MENU: f32 = 250.0;

/// Caixa de menu por cima da janela, com o canto de cima à esquerda em `canto`; clicar fora manda `fechar`.
/// Atalho começando com § abre uma seção: com título, ou só o traço se o título for vazio.
/// `§título|atalho` abre a seção e ainda mostra o atalho do item.
/// `altura` é a da janela: o menu que não cabe rola.
fn menu_flutuante<'a>(itens: Vec<Item>, canto: Point, altura: f32, fechar: Msg) -> Element<'a, Msg> {
    let mut lista = column![].spacing(1).width(Length::FILL);
    let mut primeiro = true;
    for (rotulo, atalho, msg, marcado) in itens {
        let (secao, atalho) = match atalho.strip_prefix('§') {
            Some(resto) => {
                let (titulo, atalho) = resto.split_once('|').unwrap_or((resto, ""));
                (Some(titulo), atalho)
            }
            None => (None, atalho),
        };
        if let Some(titulo) = secao {
            if !primeiro {
                lista = lista.push(linha_horizontal());
            }
            if !titulo.is_empty() {
                lista = lista.push(
                    container(text(titulo).size(11).color(COR_TEXTO_MUTED())).padding([4, 10]),
                );
            }
        }
        let marca: Element<Msg> = if marcado {
            icone_traco("check", 13.0).into()
        } else {
            Space::new(13.0, 0.0).into()
        };
        primeiro = false;
        lista = lista.push(
            button(
                row![
                    marca,
                    text(rotulo).size(12).width(Length::FILL),
                    text(atalho).size(11).color(COR_TEXTO_MUTED())
                ]
                .spacing(8)
                .align(Align::Center),
            )
            .on_press(msg)
            .width(Length::FILL)
            .padding([5, 10])
            .style(|_, s| item_lista(false, s, 5.0)),
        );
    }
    let lista = rolagem(lista).height(Length::Shrink).max_height((altura - canto.y - 16.0).max(80.0));
    let caixa = container(lista).width(LARGURA_MENU).padding(4).style(|_| {
        fundo(COR_PAINEL())
            .border(Border::rounded(8.0).color(COR_BORDA(), 1.0))
            .shadow(Shadow {
                color: Color::rgba(0.0, 0.0, 0.0, 0.3),
                offset: Point::new(0.0, 8.0),
                blur: 24.0,
            })
    });
    let fundo_clique = mouse_area(Space::new(Length::FILL, Length::FILL)).on_press(fechar);
    stack![
        fundo_clique,
        container(caixa).padding(Padding {
            top: canto.y,
            left: canto.x,
            right: 0.0,
            bottom: 0.0
        })
    ]
    .width(Length::FILL)
    .height(Length::FILL)
    .into()
}

/// Botão de texto do topo do painel Git; o comando roda no terminal.
fn botao_git(rotulo: &'static str, comando: &'static str) -> Element<'static, Msg> {
    tooltip(
        button(text(rotulo).size(11).color(COR_TEXTO_MUTED()))
            .on_press(Msg::GitRemoto(comando))
            .padding([2, 6])
            .style(|_, s| item_lista(false, s, 4.0)),
        format!("git {comando}"),
        TooltipPosition::Bottom,
    )
    .padding([3, 6])
    .style(tema::estilo_dica)
    .into()
}

/// Subtítulo com uma ação à direita ("+ todas", "− todas").
fn subtitulo_com_acao(t: String, rotulo: &'static str, msg: Msg) -> Element<'static, Msg> {
    row![
        container(subtitulo_git(t)).width(Length::FILL),
        container(
            button(text(rotulo).size(11).color(COR_TEXTO_MUTED()))
                .on_press(msg)
                .padding([1, 6])
                .style(|_, s| item_lista(false, s, 4.0))
        )
        .padding([0, 8]),
    ]
    .align(Align::Center)
    .into()
}

fn subtitulo_git(t: String) -> Element<'static, Msg> {
    container(text(t).size(11).font(NEGRITO).color(COR_TEXTO_MUTED()))
        .padding([4, 12])
        .into()
}

/// Cor de cada ramo pela coluna do desenho, para os ramos se distinguirem.
fn cor_do_ramo(coluna: usize) -> Color {
    const CORES: [Color; 5] = [
        Color::rgb(0.71, 0.61, 0.96),
        Color::rgb(0.42, 0.75, 0.5),
        Color::rgb(0.9, 0.7, 0.25),
        Color::rgb(0.4, 0.68, 0.96),
        Color::rgb(0.93, 0.5, 0.6),
    ];
    CORES[(coluna / 2) % CORES.len()]
}

impl Code {
    /// Arquivo mudado (em Mudanças ou dentro de um commit do gráfico): nome e sigla colorida;
    /// `acao` é o + ou − de preparar.
    fn linha_mudanca<'a>(
        &self,
        sigla: &str,
        p: &Path,
        ao_clicar: Msg,
        recuo: f32,
        acao: Option<(&'static str, Msg)>,
    ) -> Element<'a, Msg> {
        let cor = match sigla {
            "M" | "MM" | "AM" => AMARELO,
            "D" => COR_ERRO(),
            _ => VERDE,
        };
        let nome = self.relativo(p).display().to_string();
        let mut linha = row![text(nome).size(12).width(Length::FILL)]
            .spacing(6)
            .align(Align::Center);
        if let Some((sinal, msg)) = acao {
            let dica = if sinal == "+" { "Preparar" } else { "Tirar da preparação" };
            linha = linha.push(
                tooltip(
                    button(text(sinal).font(MONO).size(12).color(COR_TEXTO_MUTED()))
                        .on_press(msg)
                        .padding([0, 5])
                        .style(|_, s| item_lista(false, s, 4.0)),
                    dica,
                    TooltipPosition::Left,
                )
                .style(tema::estilo_dica),
            );
        }
        button(linha.push(text(sigla.to_string()).font(MONO).size(11).color(cor)))
        .on_press(ao_clicar)
        .width(Length::FILL)
        .padding(Padding {
            top: 3.0,
            bottom: 3.0,
            left: recuo,
            right: 12.0,
        })
        .style(|_, s| item_lista(false, s, 0.0))
        .into()
    }
}

/// Linha do gráfico; clicar num commit abre (ou fecha) a lista de arquivos dele.
fn linha_grafo(l: &LinhaGrafo, aberto: bool) -> Element<'_, Msg> {
    let desenho = row(l.grafo.chars().enumerate().map(|(i, ch)| {
        let simbolo = if ch == '*' { '●' } else { ch };
        text(simbolo.to_string())
            .font(MONO)
            .size(if ch == '*' { 10 } else { 12 })
            .color(cor_do_ramo(i))
            .width(7.0)
            .height(18.0)
            .align_x(Align::Center)
            .into()
    }));
    let Some(c) = &l.commit else {
        return container(desenho).padding([0, 12]).height(18.0).into();
    };
    let mut linha = row![desenho].spacing(6).align(Align::Center);
    for r in &c.refs {
        let cabeca = r.starts_with("HEAD");
        let nome = r.trim_start_matches("HEAD -> ").trim_start_matches("tag: ");
        linha = linha.push(
            container(text(nome.to_string()).size(10).font(MONO).color(if cabeca {
                COR_PAINEL()
            } else {
                COR_TEXTO()
            }))
            .padding([0, 4])
            .style(move |_| {
                fundo(if cabeca {
                    COR_AZUL_ACENTO()
                } else {
                    Color::TRANSPARENT
                })
                .border(Border::rounded(4.0).color(COR_AZUL_ACENTO(), 1.0))
            }),
        );
    }
    linha = linha.push(text(c.assunto.as_str()).size(12).no_wrap());
    let dica = format!("{}\n{} · {} · {}", c.assunto, c.hash, c.autor, c.quando);
    let botao = button(container(linha).width(Length::FILL).height(18.0).clip(true))
        .on_press(Msg::AbrirCommit(c.hash.clone()))
        .width(Length::FILL)
        .padding([0, 12])
        .style(move |_, s| item_lista(aberto, s, 0.0));
    tooltip(botao, dica, TooltipPosition::Right)
        .padding([6, 8])
        .style(tema::estilo_dica)
        .into()
}

fn titulo_lado(t: &str) -> Element<'_, Msg> {
    text(t)
        .size(11)
        .font(NEGRITO)
        .color(COR_TEXTO_MUTED())
        .into()
}

pub fn nome_tema(t: Highlight) -> &'static str {
    match t {
        Highlight::SolarizedDark => "Solarized escuro",
        Highlight::Base16Mocha => "Mocha",
        Highlight::Base16Ocean => "Oceano",
        Highlight::Base16Eighties => "Anos 80",
        Highlight::InspiredGitHub => "GitHub claro",
    }
}


#[cfg(test)]
mod testes {
    #[test]
    fn arquivos_do_commit_pelo_name_status() {
        assert_eq!(
            super::ler_name_status("M\tsrc/a.rs\nR100\tvelho.rs\tnovo.rs\nA\tb c.md\n"),
            [
                ("M".to_string(), "src/a.rs".to_string()),
                ("R".into(), "novo.rs".into()),
                ("A".into(), "b c.md".into()),
            ]
        );
    }

    #[test]
    fn le_a_diferenca_com_os_numeros_de_linha() {
        let d = super::ler_diff(
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,3 +3,3 @@ fn a()\n um\n-dois\n+2\n tres\n\\ No newline at end of file\n",
        );
        let resumo: Vec<_> = d.iter().map(|l| (l.tipo, l.antes, l.depois)).collect();
        assert_eq!(
            resumo,
            [
                ('@', None, None),
                (' ', Some(3), Some(3)),
                ('-', Some(4), None),
                ('+', None, Some(4)),
                (' ', Some(5), Some(5)),
            ]
        );
        assert_eq!(d[0].texto, "fn a()");
        assert_eq!(d[2].texto, "dois");
    }

    #[test]
    fn grafo_separa_desenho_e_commit() {
        let v = super::ler_grafo(
            "* \u{1}abc1234\tHEAD -> master, origin/master\tprimeiro\tAna\thá 2 dias\n|\\  \n",
        );
        assert_eq!(v.len(), 2);
        let c = v[0].commit.as_ref().unwrap();
        assert_eq!(
            (
                v[0].grafo.as_str(),
                c.hash.as_str(),
                c.refs.len(),
                c.assunto.as_str()
            ),
            ("*", "abc1234", 2, "primeiro")
        );
        assert!(v[1].commit.is_none());
    }

    #[test]
    fn busca_acha_linha_e_pula_pasta_ignorada() {
        let raiz = std::env::temp_dir().join(format!("feathercode-busca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(raiz.join("target")).unwrap();
        std::fs::write(raiz.join("a.rs"), "fn main() {}\nlet Margens = 1;\n").unwrap();
        std::fs::write(raiz.join("target/b.rs"), "margens").unwrap();
        let v = super::buscar(&raiz, "margens");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].linha, v[0].texto.as_str()), (1, "let Margens = 1;"));
        let _ = std::fs::remove_dir_all(&raiz);
    }
}

/// O commit atual inclui todas as mudanças rastreadas e os nomes dos arquivos novos.
pub async fn titulo_por_ia(raiz: PathBuf, provedor: agente::Provedor) -> Result<String, String> {
    let executar = |args: Vec<&'static str>| {
        crate::sistema::comando("git")
            .args(args)
            .current_dir(&raiz)
            .kill_on_drop(true)
            .output()
    };
    let diff = executar(vec!["diff", "--no-ext-diff", "--no-textconv", "HEAD", "--"])
        .await
        .map_err(|e| e.to_string())?;
    let texto = if diff.status.success() {
        String::from_utf8_lossy(&diff.stdout).into_owned()
    } else {
        // Antes do primeiro commit, HEAD ainda não existe.
        let mut texto = String::new();
        for args in [
            vec!["diff", "--no-ext-diff", "--no-textconv", "--cached", "--"],
            vec!["diff", "--no-ext-diff", "--no-textconv", "--"],
        ] {
            let saida = executar(args).await.map_err(|e| e.to_string())?;
            if !saida.status.success() {
                return Err(String::from_utf8_lossy(&saida.stderr).trim().to_owned());
            }
            texto.push_str(&String::from_utf8_lossy(&saida.stdout));
        }
        texto
    };
    let novos = executar(vec!["ls-files", "--others", "--exclude-standard"])
        .await
        .map_err(|e| e.to_string())?;
    if !novos.status.success() {
        return Err(String::from_utf8_lossy(&novos.stderr).trim().to_owned());
    }
    let contexto = format!(
        "Arquivos novos (nomes):\n{}\nDiferenças rastreadas:\n{}",
        String::from_utf8_lossy(&novos.stdout)
            .chars()
            .take(8_000)
            .collect::<String>(),
        texto.chars().take(40_000).collect::<String>()
    );
    if texto.trim().is_empty() && novos.stdout.is_empty() {
        return Err("Não há alterações para resumir.".into());
    }
    agente::sugerir_titulo(provedor, raiz, contexto).await
}

#[cfg(test)]
mod testes_status {
    use super::*;

    #[test]
    fn status_separa_preparadas_de_mudancas() {
        let raiz = Path::new("/r");
        let (p, m) = ler_status("M  a.rs\nMM b.rs\n M c.rs\n?? novo.rs\nR  velho.rs -> d.rs\n D e.rs\n", raiz);
        let nomes = |v: &[(String, PathBuf)]| {
            v.iter()
                .map(|(s, c)| format!("{s} {}", c.strip_prefix(raiz).unwrap().display()))
                .collect::<Vec<_>>()
        };
        assert_eq!(nomes(&p), ["M a.rs", "M b.rs", "R d.rs"]);
        assert_eq!(nomes(&m), ["M b.rs", "M c.rs", "U novo.rs", "D e.rs"]);
    }

    #[test]
    fn preparar_tirar_e_commit_so_do_preparado() {
        let raiz = std::env::temp_dir().join(format!("feathercode-preparar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).unwrap();
        let git = |args: &[&str]| {
            let s = std::process::Command::new("git").args(args).current_dir(&raiz).output().unwrap();
            String::from_utf8_lossy(&s.stdout).into_owned()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Teste"]);
        git(&["config", "user.email", "teste@exemplo"]);
        std::fs::write(raiz.join("a.txt"), "a").unwrap();
        std::fs::write(raiz.join("b.txt"), "b").unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            // Sem commit ainda: tirar da preparação cai no `git rm --cached`.
            preparar(raiz.clone(), Some(raiz.join("a.txt")), true).await.unwrap();
            preparar(raiz.clone(), Some(raiz.join("a.txt")), false).await.unwrap();
            assert_eq!(git(&["status", "--porcelain"]), "?? a.txt\n?? b.txt\n");
            preparar(raiz.clone(), Some(raiz.join("a.txt")), true).await.unwrap();
            commit(raiz.clone(), "só o a".into(), false).await.unwrap();
        });
        assert_eq!(git(&["status", "--porcelain"]), "?? b.txt\n");
        rt.block_on(async {
            preparar(raiz.clone(), None, true).await.unwrap();
            preparar(raiz.clone(), None, false).await.unwrap();
        });
        assert_eq!(git(&["status", "--porcelain"]), "?? b.txt\n");
        std::fs::remove_dir_all(&raiz).unwrap();
    }

    #[test]
    fn lado_a_lado_alinha_removidas_e_novas() {
        let d = ler_diff("@@ -5,3 +5,5 @@\n a\n-b\n+b1\n+b2\n+b3\n c\n-d\n");
        let pares: Vec<String> = lado_a_lado(&d)
            .iter()
            .map(|(e, d)| {
                let t = |l: &Option<&LinhaDiff>| l.map_or("_".to_string(), |l| format!("{}{}", l.tipo, l.texto));
                format!("{}|{}", t(e), t(d))
            })
            .collect();
        assert_eq!(pares, ["@|@", " a| a", "-b|+b1", "_|+b2", "_|+b3", " c| c", "-d|_"]);
    }
}
