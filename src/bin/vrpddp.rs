use ails_rust::vrpddp::{solve, Instance, Options, Route, Solution};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const HELP: &str = "Usage: vrpddp [--instance PATH] [--output PATH] [--time-limit SECONDS]
              [--workers N] [--seed N] [--warm-start PATH] [--stats PATH]
              [--iterations N] [--no-time-limit] [--no-cooperate]
              [--pool PATH] [--pool-limit N]
Instance and output default to - (stdin and stdout). The default time limit is 1 second.
--no-time-limit requires a finite iteration count. --pool writes unwrapped route columns.";

#[derive(Debug)]
enum Json {
    Null,
    Bool,
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn field(&self, key: &str) -> Result<&Self, String> {
        self.object()?
            .get(key)
            .ok_or_else(|| format!("missing JSON field {key}"))
    }

    fn object(&self) -> Result<&BTreeMap<String, Json>, String> {
        match self {
            Self::Object(values) => Ok(values),
            _ => Err("expected a JSON object".into()),
        }
    }

    fn array(&self) -> Result<&[Self], String> {
        match self {
            Self::Array(values) => Ok(values),
            _ => Err("expected a JSON array".into()),
        }
    }

    fn integer(&self) -> Result<i64, String> {
        match self {
            Self::Number(number) => number
                .parse()
                .map_err(|_| "expected a signed 64-bit integer".into()),
            _ => Err("expected an integer".into()),
        }
    }

    fn index(&self) -> Result<usize, String> {
        self.integer()?
            .try_into()
            .map_err(|_| "expected a nonnegative index".into())
    }

    fn string(&self) -> Result<&str, String> {
        match self {
            Self::String(value) => Ok(value),
            _ => Err("expected a JSON string".into()),
        }
    }

    fn matches_cost(&self, cost: i64) -> bool {
        let Self::Number(number) = self else {
            return false;
        };
        if let Ok(integer) = number.parse::<i64>() {
            return integer == cost;
        }
        let unsigned = number.strip_prefix('-').unwrap_or(number);
        let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let joined = format!("{whole}{fraction}");
        let digits = joined.trim_start_matches('0');
        if digits.is_empty() {
            return cost == 0;
        }
        if number.starts_with('-') {
            return false;
        }
        let Ok(exponent) = exponent.parse::<i64>() else {
            return false;
        };
        let shift = exponent.saturating_sub(fraction.len() as i64);
        let expected = cost.to_string();
        if shift < 0 {
            let Ok(places) = usize::try_from(shift.unsigned_abs()) else {
                return false;
            };
            let Some(end) = digits.len().checked_sub(places) else {
                return false;
            };
            &digits[..end] == expected && digits[end..].bytes().all(|digit| digit == b'0')
        } else {
            expected.strip_prefix(digits).is_some_and(|rest| {
                rest.len() as u64 == shift as u64 && rest.bytes().all(|digit| digit == b'0')
            })
        }
    }
}

struct Parser<'a> {
    input: &'a str,
    offset: usize,
}

impl<'a> Parser<'a> {
    fn parse(input: &'a str) -> Result<Json, String> {
        let mut parser = Self { input, offset: 0 };
        let value = parser.value(0)?;
        parser.whitespace();
        if parser.byte().is_some() {
            return Err(parser.error("trailing content"));
        }
        Ok(value)
    }

    fn error(&self, message: &str) -> String {
        format!("invalid JSON at byte {}: {message}", self.offset)
    }

    fn byte(&self) -> Option<u8> {
        self.input.as_bytes().get(self.offset).copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.byte() == Some(byte) {
            self.offset += 1;
            return true;
        }
        false
    }

    fn whitespace(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.offset += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 128 {
            return Err(self.error("nesting exceeds 128 levels"));
        }
        self.whitespace();
        match self.byte() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Json::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.literal("true", Json::Bool),
            Some(b'f') => self.literal("false", Json::Bool),
            Some(b'n') => self.literal("null", Json::Null),
            _ => Err(self.error("expected a value")),
        }
    }

    fn literal(&mut self, name: &str, value: Json) -> Result<Json, String> {
        if !self.input[self.offset..].starts_with(name) {
            return Err(self.error("unknown literal"));
        }
        self.offset += name.len();
        Ok(value)
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.offset += 1;
        self.whitespace();
        let mut values = Vec::new();
        if !self.take(b']') {
            loop {
                values.push(self.value(depth + 1)?);
                self.whitespace();
                if self.take(b']') {
                    break;
                }
                if !self.take(b',') {
                    return Err(self.error("expected comma or ]"));
                }
            }
        }
        Ok(Json::Array(values))
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.offset += 1;
        self.whitespace();
        let mut values = BTreeMap::new();
        if !self.take(b'}') {
            loop {
                self.whitespace();
                let key = self.string()?;
                self.whitespace();
                if !self.take(b':') {
                    return Err(self.error("expected colon"));
                }
                if values.insert(key, self.value(depth + 1)?).is_some() {
                    return Err(self.error("duplicate object key"));
                }
                self.whitespace();
                if self.take(b'}') {
                    break;
                }
                if !self.take(b',') {
                    return Err(self.error("expected comma or }"));
                }
            }
        }
        Ok(Json::Object(values))
    }

    fn digits(&mut self) -> Result<(), String> {
        let start = self.offset;
        while matches!(self.byte(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
        if self.offset == start {
            return Err(self.error("expected a digit"));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.offset;
        self.take(b'-');
        if !self.take(b'0') {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        Ok(Json::Number(self.input[start..self.offset].into()))
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.take(b'"') {
            return Err(self.error("expected a string"));
        }
        let mut decoded = String::new();
        while let Some(ch) = self.input[self.offset..].chars().next() {
            self.offset += ch.len_utf8();
            match ch {
                '"' => return Ok(decoded),
                '\\' => decoded.push(self.escape()?),
                '\u{0}'..='\u{1f}' => return Err(self.error("control character in a string")),
                _ => decoded.push(ch),
            }
        }
        Err(self.error("unterminated string"))
    }

    fn escape(&mut self) -> Result<char, String> {
        let byte = self.byte().ok_or_else(|| self.error("incomplete escape"))?;
        self.offset += 1;
        match byte {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{8}'),
            b'f' => Ok('\u{c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => {
                let high = self.hex4()?;
                let code = if (0xd800..=0xdbff).contains(&high) {
                    if !self.take(b'\\') || !self.take(b'u') {
                        return Err(self.error("missing low surrogate"));
                    }
                    let low = self.hex4()?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(self.error("invalid low surrogate"));
                    }
                    0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)
                } else {
                    high
                };
                char::from_u32(code).ok_or_else(|| self.error("invalid Unicode escape"))
            }
            _ => Err(self.error("unknown string escape")),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0;
        for _ in 0..4 {
            let digit = self
                .byte()
                .and_then(|byte| char::from(byte).to_digit(16))
                .ok_or_else(|| self.error("invalid Unicode escape"))?;
            value = value * 16 + digit;
            self.offset += 1;
        }
        Ok(value)
    }
}

fn read_json(path: &str) -> Result<Json, Box<dyn Error>> {
    let mut input = String::new();
    if path == "-" {
        io::stdin().lock().read_to_string(&mut input)?;
    } else {
        File::open(path)?.read_to_string(&mut input)?;
    }
    Parser::parse(&input).map_err(Into::into)
}

fn read_instance(data: &Json) -> Result<Instance, String> {
    let n = data.field("num_customers")?.index()?;
    let capacity = data.field("vehicle_capacity")?.integer()?;
    let customers = data.field("customers")?.array()?;
    if customers.len() != n {
        return Err("num_customers does not match customers length".into());
    }

    let mut demands = vec![None; n];
    for customer in customers {
        let id = customer.field("id")?.index()?;
        if id == 0 || id > n || demands[id - 1].is_some() {
            return Err(format!("out-of-range or duplicate customer id {id}"));
        }
        let delivery = customer.field("delivery_demand")?.integer()?;
        let pickup = customer.field("pickup_demand")?.integer()?;
        demands[id - 1] = Some((delivery, pickup));
    }
    let (delivery, pickup) = demands.into_iter().flatten().unzip();
    let distance = data
        .field("distance_matrix")?
        .array()?
        .iter()
        .map(|row| row.array()?.iter().map(Json::integer).collect())
        .collect::<Result<Vec<Vec<i64>>, String>>()?;
    Instance::new(capacity, delivery, pickup, distance)
}

fn read_warm_start(inst: &Instance, data: &Json) -> Result<Solution, String> {
    let raw_routes = data.field("routes")?.array()?;
    let mut routes = Vec::with_capacity(raw_routes.len());
    for route in raw_routes {
        let nodes = route.array()?;
        if nodes.len() < 3 || nodes[0].index()? != 0 || nodes[nodes.len() - 1].index()? != 0 {
            return Err("warm-start routes must be depot-wrapped and nonempty".into());
        }
        routes.push(
            nodes[1..nodes.len() - 1]
                .iter()
                .map(Json::index)
                .collect::<Result<Route, String>>()?,
        );
    }
    let warm = inst.evaluate(&routes)?;
    if let Some(value) = data.object()?.get("objective_value") {
        if !value.matches_cost(warm.cost) {
            return Err("warm-start objective does not match its routes".into());
        }
    }
    if let Some(details) = data.object()?.get("routes_detailed") {
        check_details(inst, &routes, details)?;
    }
    Ok(warm)
}

fn detail(inst: &Instance, node: usize) -> (&'static str, usize, i64, i64) {
    if node == 0 {
        ("depot", 0, 0, 0)
    } else if node <= inst.n() {
        ("linehaul", node, inst.demand(node), 0)
    } else {
        ("backhaul", node - inst.n(), 0, inst.demand(node))
    }
}

fn check_details(inst: &Instance, routes: &[Route], details: &Json) -> Result<(), String> {
    let detailed_routes = details.array()?;
    if detailed_routes.len() != routes.len() {
        return Err("warm-start route details have the wrong number of routes".into());
    }
    for (route, detailed_route) in routes.iter().zip(detailed_routes) {
        let stops = detailed_route.array()?;
        if stops.len() != route.len() + 2 {
            return Err("warm-start route details have the wrong number of stops".into());
        }
        for (node, stop) in wrapped(route).zip(stops) {
            let (role, customer, delivery, pickup) = detail(inst, node);
            if stop.field("node_id")?.index()? != node
                || stop.field("role")?.string()? != role
                || stop.field("customer_id")?.index()? != customer
                || stop.field("delivery")?.integer()? != delivery
                || stop.field("pickup")?.integer()? != pickup
            {
                return Err(format!("warm-start route details disagree for node {node}"));
            }
        }
    }
    Ok(())
}

fn wrapped(route: &[usize]) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0)
        .chain(route.iter().copied())
        .chain(std::iter::once(0))
}

fn write_routes(out: &mut dyn Write, routes: &[Route], wrap: bool) -> io::Result<()> {
    write!(out, "[")?;
    for (route_index, route) in routes.iter().enumerate() {
        if route_index != 0 {
            write!(out, ",")?;
        }
        write!(out, "[")?;
        let mut write_nodes = |nodes: &mut dyn Iterator<Item = usize>| -> io::Result<()> {
            for (stop_index, node) in nodes.enumerate() {
                if stop_index != 0 {
                    write!(out, ",")?;
                }
                write!(out, "{node}")?;
            }
            Ok(())
        };
        if wrap {
            write_nodes(&mut wrapped(route))?;
        } else {
            write_nodes(&mut route.iter().copied())?;
        }
        write!(out, "]")?;
    }
    write!(out, "]")
}

fn write_solution(out: &mut dyn Write, inst: &Instance, sol: &Solution) -> io::Result<()> {
    write!(out, "{{\"objective_value\":{},\"routes\":", sol.cost)?;
    write_routes(out, &sol.routes, true)?;
    write!(out, ",\"routes_detailed\":[")?;
    for (route_index, route) in sol.routes.iter().enumerate() {
        if route_index != 0 {
            write!(out, ",")?;
        }
        write!(out, "[")?;
        for (stop_index, node) in wrapped(route).enumerate() {
            if stop_index != 0 {
                write!(out, ",")?;
            }
            let (role, customer, delivery, pickup) = detail(inst, node);
            write!(
                out,
                "{{\"node_id\":{node},\"role\":\"{role}\",\"customer_id\":{customer},\"delivery\":{delivery},\"pickup\":{pickup}}}"
            )?;
        }
        write!(out, "]")?;
    }
    writeln!(out, "]}}")
}

fn writer(path: &str) -> io::Result<BufWriter<Box<dyn Write>>> {
    let output: Box<dyn Write> = if path == "-" {
        Box::new(io::stdout().lock())
    } else {
        Box::new(File::create(path)?)
    };
    Ok(BufWriter::new(output))
}

struct Args {
    instance: String,
    output: String,
    warm_start: Option<String>,
    stats: Option<String>,
    pool: Option<String>,
    options: Options,
}

fn args() -> Result<Option<Args>, Box<dyn Error>> {
    let mut args = Args {
        instance: "-".into(),
        output: "-".into(),
        warm_start: None,
        stats: None,
        pool: None,
        options: Options::default(),
    };
    let mut flags = env::args().skip(1);
    while let Some(flag) = flags.next() {
        let mut value = || {
            flags
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--instance" => args.instance = value()?,
            "--output" => args.output = value()?,
            "--warm-start" => args.warm_start = Some(value()?),
            "--stats" => args.stats = Some(value()?),
            "--pool" => args.pool = Some(value()?),
            "--pool-limit" => args.options.pool_limit = value()?.parse()?,
            "--seed" => args.options.seed = value()?.parse()?,
            "--workers" => args.options.workers = value()?.parse()?,
            "--iterations" => args.options.iterations = value()?.parse()?,
            "--time-limit" => {
                let seconds = value()?.parse()?;
                args.options.time_limit = Some(Duration::try_from_secs_f64(seconds)?);
            }
            "--no-time-limit" => args.options.time_limit = None,
            "--no-cooperate" => args.options.cooperate = false,
            _ => return Err(format!("unknown argument {flag}; see --help").into()),
        }
    }
    if args.instance == "-" && args.warm_start.as_deref() == Some("-") {
        return Err("instance and warm start cannot both use stdin".into());
    }
    if args.stats.as_ref() == Some(&args.output)
        || args.pool.as_ref() == Some(&args.output)
        || (args.stats.is_some() && args.stats == args.pool)
    {
        return Err("output, stats and pool destinations must differ".into());
    }
    Ok(Some(args))
}

fn run(started: Instant) -> Result<(), Box<dyn Error>> {
    let Some(mut args) = args()? else {
        println!("{HELP}");
        return Ok(());
    };
    let inst = read_instance(&read_json(&args.instance)?)?;
    let warm = args
        .warm_start
        .as_deref()
        .map(|path| read_warm_start(&inst, &read_json(path)?).map_err(Box::<dyn Error>::from))
        .transpose()?;

    if let Some(limit) = args.options.time_limit {
        let output_margin = (limit / 50).min(Duration::from_millis(150));
        args.options.time_limit = Some(limit.saturating_sub(started.elapsed() + output_margin));
    }
    let outcome = solve(&inst, &args.options, warm.as_ref())?;
    let checked = inst.evaluate(&outcome.best.routes)?;
    if checked.cost != outcome.best.cost {
        return Err("solver objective does not match its routes".into());
    }
    let mut output = writer(&args.output)?;
    write_solution(&mut output, &inst, &checked)?;
    output.flush()?;
    if let Some(path) = args.pool {
        let mut pool = writer(&path)?;
        write_routes(&mut pool, &outcome.pool, false)?;
        writeln!(pool)?;
        pool.flush()?;
    }
    if let Some(path) = args.stats {
        let mut stats = writer(&path)?;
        writeln!(
            stats,
            "{{\"iterations\":{},\"accepted\":{},\"improvements\":{},\"pool_size\":{},\"cost\":{},\"elapsed_seconds\":{:.6}}}",
            outcome.iterations,
            outcome.accepted,
            outcome.improvements,
            outcome.pool.len(),
            checked.cost,
            started.elapsed().as_secs_f64(),
        )?;
        stats.flush()?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Instant::now()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vrpddp: {error}");
            ExitCode::FAILURE
        }
    }
}
