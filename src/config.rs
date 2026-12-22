//! Preferências do FeatherCode: tema e recentes. Um JSON na pasta de config do sistema.
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RECENTES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tema {
    Escuro,
    Claro,
    Sistema,
}

impl Tema {
    pub fn escuro(self) -> bool {
        match self {
            Tema::Escuro => true,
            Tema::Claro => false,
            Tema::Sistema => feather_ui::tema::escuro_resolvido(true, false),
        }
    }
}

/// Pasta ou arquivo aberto, com o momento (segundos desde 1970).
#[derive(Debug, Clone)]
pub struct Recente {
    pub caminho: PathBuf,
    pub quando: u64,
    /// Só das pastas: os arquivos que estavam abertos, para reabrir junto.
    pub abas: Vec<PathBuf>,
}

pub struct Config {
    pub tema: Tema,
    pub pastas: Vec<Recente>,
    pub arquivos: Vec<Recente>,
    /// Onde a pessoa criou ou clonou o último projeto.
    pub pasta_projetos: Option<PathBuf>,
    pub iniciar_git: bool,
    /// A tela de boas-vindas já foi vista.
    pub boas_vindas: bool,
    /// Índice em `highlighter::Theme::ALL`; sem escolha, segue o tema claro/escuro.
    pub tema_codigo: Option<usize>,
    /// Alterna tons suaves no fundo das linhas do código.
    pub linhas_alternadas: bool,
    /// Grava as abas com mudança a cada poucos segundos.
    pub salvar_sozinho: bool,
    /// Diferença em linha (+/−) em vez de lado a lado.
    pub diff_em_linha: bool,
    /// Pontos nos espaços e setas nos tabs do editor.
    pub mostrar_invisiveis: bool,
    /// Quantas vezes o app abriu na página inicial (`feather_ui::opiniao::ao_abrir`).
    pub aberturas: u32,
}

fn caminho() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("feathercode").join("config.json"))
}

/// O JSON estragado sai da frente como `config.json.ruim`: a próxima gravação não apaga o que havia nele.
fn ler_json(c: &std::path::Path) -> Option<Value> {
    let v = serde_json::from_slice(&std::fs::read(c).ok()?).ok();
    if v.is_none() {
        let _ = std::fs::rename(c, c.with_extension("json.ruim"));
    }
    v
}

pub fn agora() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Config {
    pub fn ler() -> Self {
        let v: Value = caminho()
            .and_then(|c| ler_json(&c))
            .unwrap_or(Value::Null);
        // Aceita a lista antiga (só caminhos) e a nova ({caminho, quando}).
        let lista = |k: &str| {
            v[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    let caminho = r.as_str().or(r["caminho"].as_str())?;
                    Some(Recente {
                        caminho: caminho.into(),
                        quando: r["quando"].as_u64().unwrap_or(0),
                        abas: r["abas"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(PathBuf::from)).collect(),
                    })
                })
                .collect()
        };
        let tema = match v["tema"].as_str() {
            Some("claro") => Tema::Claro,
            Some("sistema") => Tema::Sistema,
            Some(_) => Tema::Escuro,
            None if v["escuro"] == false => Tema::Claro,
            // Primeira abertura: escuro, como o artifact aprovado.
            None => Tema::Escuro,
        };
        Config {
            tema,
            pastas: lista("pastas"),
            arquivos: lista("arquivos"),
            pasta_projetos: v["pasta_projetos"].as_str().map(PathBuf::from),
            iniciar_git: v["iniciar_git"].as_bool().unwrap_or(true),
            boas_vindas: v["boas_vindas"].as_bool().unwrap_or(false),
            tema_codigo: v["tema_codigo"].as_u64().map(|n| n as usize),
            linhas_alternadas: v["linhas_alternadas"].as_bool().unwrap_or(false),
            salvar_sozinho: v["salvar_sozinho"].as_bool().unwrap_or(false),
            diff_em_linha: v["diff_em_linha"].as_bool().unwrap_or(false),
            mostrar_invisiveis: v["mostrar_invisiveis"].as_bool().unwrap_or(false),
            aberturas: v["aberturas"].as_u64().unwrap_or(0) as u32,
        }
    }

    pub fn gravar(&self) {
        // A foto de conferência não mexe nos recentes de quem usa o app.
        if std::env::var_os("FEATHERCODE_CAPTURAR").is_some() {
            return;
        }
        let Some(c) = caminho() else { return };
        let lista = |l: &[Recente]| {
            l.iter()
                .map(|r| match r.abas.is_empty() {
                    true => json!({"caminho": r.caminho, "quando": r.quando}),
                    false => json!({"caminho": r.caminho, "quando": r.quando, "abas": r.abas}),
                })
                .collect::<Vec<_>>()
        };
        let tema = match self.tema {
            Tema::Escuro => "escuro",
            Tema::Claro => "claro",
            Tema::Sistema => "sistema",
        };
        let v = json!({
            "tema": tema,
            "pastas": lista(&self.pastas),
            "arquivos": lista(&self.arquivos),
            "pasta_projetos": self.pasta_projetos,
            "iniciar_git": self.iniciar_git,
            "boas_vindas": self.boas_vindas,
            "tema_codigo": self.tema_codigo,
            "linhas_alternadas": self.linhas_alternadas,
            "salvar_sozinho": self.salvar_sozinho,
            "diff_em_linha": self.diff_em_linha,
            "mostrar_invisiveis": self.mostrar_invisiveis,
            "aberturas": self.aberturas,
        });
        // Preferência perdida não é dado do usuário: falha ao gravar só é ignorada.
        let _ = std::fs::create_dir_all(c.parent().expect("config tem pasta"));
        // Ao lado e troca: gravar por cima deixava o arquivo vazio com o disco cheio, ou lido pela metade por outra janela.
        // O nome leva o processo: duas janelas gravando juntas não usam o mesmo arquivo ao lado.
        let ao_lado = c.with_extension(format!("json.{}.tmp", std::process::id()));
        if std::fs::write(&ao_lado, v.to_string()).and_then(|()| std::fs::rename(&ao_lado, c)).is_err() {
            let _ = std::fs::remove_file(ao_lado);
        }
    }

    pub fn usar_pasta(&mut self, p: PathBuf) {
        recente(&mut self.pastas, p);
        self.gravar();
    }

    pub fn usar_arquivo(&mut self, p: PathBuf) {
        recente(&mut self.arquivos, p);
        self.gravar();
    }
}

fn recente(lista: &mut Vec<Recente>, p: PathBuf) {
    let abas = lista.iter().find(|x| x.caminho == p).map(|x| x.abas.clone()).unwrap_or_default();
    lista.retain(|x| x.caminho != p);
    lista.insert(
        0,
        Recente {
            caminho: p,
            quando: agora(),
            abas,
        },
    );
    lista.truncate(MAX_RECENTES);
}

/// "agora", "há 5 min", "há 2 h", "ontem", "há 3 dias".
pub fn ha_quanto(quando: u64, agora: u64) -> String {
    if quando == 0 {
        return String::new();
    }
    let s = agora.saturating_sub(quando);
    match s {
        0..60 => "agora".into(),
        60..3_600 => format!("há {} min", s / 60),
        3_600..86_400 => format!("há {} h", s / 3_600),
        86_400..172_800 => "ontem".into(),
        _ => format!("há {} dias", s / 86_400),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn recente_vai_para_o_topo_sem_repetir() {
        let mut v: Vec<Recente> = ["a", "b", "c"]
            .iter()
            .map(|c| Recente {
                caminho: c.into(),
                quando: 0,
                abas: vec![],
            })
            .collect();
        v[2].abas = vec!["c/x.rs".into()];
        recente(&mut v, "c".into());
        // Voltar a uma pasta guarda as abas que ela tinha.
        assert_eq!(v[0].abas, [PathBuf::from("c/x.rs")]);
        assert_eq!(
            v.iter()
                .map(|r| r.caminho.to_str().unwrap())
                .collect::<Vec<_>>(),
            ["c", "a", "b"]
        );
        assert!(v[0].quando > 0);
    }

    #[test]
    fn tempo_em_palavras() {
        assert_eq!(ha_quanto(1_000, 1_030), "agora");
        assert_eq!(ha_quanto(1_000, 1_000 + 300), "há 5 min");
        assert_eq!(ha_quanto(1_000, 1_000 + 7_200), "há 2 h");
        assert_eq!(ha_quanto(1_000, 1_000 + 90_000), "ontem");
        assert_eq!(ha_quanto(1_000, 1_000 + 3 * 86_400), "há 3 dias");
        assert_eq!(ha_quanto(0, 5), "");
    }

    #[test]
    fn json_estragado_fica_guardado_ao_lado() {
        let pasta = std::env::temp_dir().join(format!("feathercode-config-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let c = pasta.join("config.json");
        std::fs::write(&c, "{\"tema\": \"cla").unwrap();
        assert!(super::ler_json(&c).is_none());
        assert_eq!(std::fs::read_to_string(pasta.join("config.json.ruim")).unwrap(), "{\"tema\": \"cla");
        std::fs::write(&c, "{\"aberturas\": 3}").unwrap();
        assert_eq!(super::ler_json(&c).unwrap()["aberturas"], 3);
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
