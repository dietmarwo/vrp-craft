#[allow(dead_code)]
#[path = "src/selectors/parameters.rs"]
mod parameters;

use parameters::SelectorParameters;
use std::{
    collections::BTreeMap,
    env,
    fmt::Write,
    fs::{self, File},
    io::{Read, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const MAX_SOURCE_BYTES: u64 = 8192;
const MAX_SCORE_TOKENS: usize = 96;

struct Source {
    digest: String,
    fields: BTreeMap<String, String>,
}

impl Source {
    fn load(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_SOURCE_BYTES {
            return Err(format!("candidate exceeds {MAX_SOURCE_BYTES} bytes"));
        }
        let source = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
        let mut lines = source.lines().map(str::trim);
        if lines.next() != Some("AILS-CANDIDATE 1") {
            return Err("expected AILS-CANDIDATE 1 header".into());
        }
        let mut fields = BTreeMap::new();
        for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (key, value) = line
                .split_once('=')
                .ok_or("expected key=value declaration")?;
            if fields
                .insert(key.trim().to_owned(), value.trim().to_owned())
                .is_some()
            {
                return Err(format!("duplicate declaration {}", key.trim()));
            }
        }
        let digest = sha256(&bytes)?;
        Ok(Self { digest, fields })
    }

    fn remove(&mut self, field: &str) -> Result<String, String> {
        self.fields
            .remove(field)
            .ok_or_else(|| format!("missing {field} declaration"))
    }

    fn compile(mut self) -> Result<(&'static str, String), String> {
        let kind = self.remove("kind")?;
        match kind.as_str() {
            "designed" => {
                let strategy = match self.remove("strategy")?.as_str() {
                    "rank" => "Strategy::Rank",
                    "greedy" => "Strategy::Greedy",
                    _ => return Err("expected strategy rank or greedy".into()),
                };
                let anchor = match self.remove("anchor")?.as_str() {
                    "random" => "Anchor::Random",
                    "demand" => "Anchor::Demand",
                    "depot" => "Anchor::Depot",
                    _ => return Err("expected anchor random, demand or depot".into()),
                };
                let (features, code) = compile_score(&self.remove("score")?)?;
                if let Some(key) = self.fields.keys().next() {
                    return Err(format!("unknown designed declaration {key}"));
                }
                Ok((
                    "designed",
                    format!(
                        "const DESIGNED: Option<Design> = Some(Design {{\n    digest: {:?},\n    strategy: {strategy},\n    anchor: {anchor},\n    features: {features},\n    score,\n}});\n{code}",
                        self.digest
                    ),
                ))
            }
            "tuned" => {
                let base = self.remove("base")?;
                let params = SelectorParameters::parse(
                    &base,
                    self.fields.iter().map(|(key, value)| (&**key, &**value)),
                )?;
                Ok((
                    "tuned",
                    format!(
                        "const TUNED_PARAMS: Option<SelectorParameters> = Some({params:?});\nconst TUNED_DIGEST: Option<&str> = Some({:?});\n",
                        self.digest
                    ),
                ))
            }
            _ => Err("expected candidate kind designed or tuned".into()),
        }
    }
}

fn compile_score(score: &str) -> Result<(u16, String), String> {
    let mut features = 0;
    let mut stack = Vec::new();
    let mut output = String::from("fn score(input: ScoreFeatures) -> Option<f64> {\n");
    let mut uses_input = false;
    for (index, token) in score.split_whitespace().enumerate() {
        if index >= MAX_SCORE_TOKENS {
            return Err(format!("score exceeds {MAX_SCORE_TOKENS} tokens"));
        }
        if let Some(position) = [
            "demand",
            "depot",
            "anchor",
            "last",
            "saving",
            "successor",
            "same_route",
            "step",
            "noise",
        ]
        .iter()
        .position(|&name| name == token)
        {
            uses_input = true;
            features |= 1 << position;
            stack.push(format!("input.{token}"));
            continue;
        }
        let mut pop = || {
            stack
                .pop()
                .ok_or_else(|| format!("missing operand for {token}"))
        };
        let expression = match token {
            "+" | "-" | "*" | "/" | "min" | "max" => {
                let right = pop()?;
                let left = pop()?;
                match token {
                    "min" | "max" => format!("({left}).{token}({right})"),
                    _ => format!("{left} {token} {right}"),
                }
            }
            "abs" | "sqrt" => format!("({}).{token}()", pop()?),
            "log1p" => format!("({}).ln_1p()", pop()?),
            _ => {
                let numeric: f64 = token
                    .parse()
                    .map_err(|_| format!("unknown score token {token:?}"))?;
                if !numeric.is_finite() {
                    return Err("score constants must be finite".into());
                }
                stack.push(format!("{numeric:?}_f64"));
                continue;
            }
        };
        writeln!(output, "    let v{index} = checked({expression})?;").unwrap();
        stack.push(format!("v{index}"));
    }
    if stack.len() != 1 {
        return Err("score must produce exactly one value".into());
    }
    writeln!(output, "    checked({})\n}}", stack[0]).unwrap();
    if !uses_input {
        output = output.replacen("score(input:", "score(_input:", 1);
    }
    Ok((features, output))
}

fn sha256(bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("start sha256sum: {error}"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(bytes)
        .map_err(|error| format!("hash candidate source: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    let digest = output
        .stdout
        .get(..64)
        .and_then(|digest| std::str::from_utf8(digest).ok())
        .filter(|digest| digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .filter(|_| output.status.success())
        .ok_or("sha256sum returned no SHA-256 digest")?;
    Ok(digest.into())
}

fn load(path: &Path, expected_kind: Option<&str>) -> (&'static str, String) {
    let label = path.display().to_string();
    assert!(
        !label.contains(['\n', '\r']),
        "candidate path contains a newline"
    );
    println!("cargo:rerun-if-changed={label}");
    let (kind, source) = Source::load(path)
        .and_then(Source::compile)
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    if let Some(expected) = expected_kind {
        assert_eq!(kind, expected, "{label}: expected a {expected} candidate");
    }
    (kind, source)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/selectors/parameters.rs");
    if Path::new("candidates").is_dir() {
        println!("cargo:rerun-if-changed=candidates");
    }
    println!("cargo:rerun-if-env-changed=AILS_CANDIDATE_FILE");
    println!("cargo:rerun-if-env-changed=AILS_TUNED_FILE");
    let mut candidates = BTreeMap::new();
    let mut default_kind = "designed";
    if let Some(path) = env::var_os("AILS_CANDIDATE_FILE") {
        let (kind, code) = load(Path::new(&path), None);
        default_kind = kind;
        candidates.insert(kind, code);
    }
    if let Some(path) = env::var_os("AILS_TUNED_FILE") {
        let (kind, code) = load(Path::new(&path), Some("tuned"));
        candidates.entry(kind).or_insert(code);
    }
    for kind in ["designed", "tuned"] {
        let path = PathBuf::from(format!("candidates/frozen-{kind}.ails"));
        if !candidates.contains_key(kind) && path.is_file() {
            let (_, code) = load(&path, Some(kind));
            candidates.insert(kind, code);
        }
    }
    if !candidates.contains_key("designed") && candidates.contains_key("tuned") {
        default_kind = "tuned";
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let designed = candidates
        .remove("designed")
        .unwrap_or_else(|| "const DESIGNED: Option<Design> = None;\n".into());
    let tuned = candidates.remove("tuned").unwrap_or_else(|| {
        "const TUNED_PARAMS: Option<SelectorParameters> = None;\nconst TUNED_DIGEST: Option<&str> = None;\n".into()
    });
    fs::write(out.join("ails_candidate.rs"), designed).unwrap();
    fs::write(out.join("ails_tuned.rs"), tuned).unwrap();
    println!("cargo:rustc-env=AILS_DEFAULT_CANDIDATE_KIND={default_kind}");
}
