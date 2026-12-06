//! The body syntax reader: an authored rule body becomes statements.
//!
//! Rule bodies are authored as SPARQL group graph patterns with the
//! entry-point's arithmetic written infix. The reader turns them into
//! statements the compiler renders as executable N3, and refuses a body it
//! cannot read so an edited rule fails loudly instead of compiling to
//! something the engine never evaluated.

/// One term of a rule body: variable, prefixed name, IRI, number, string, or
/// boolean literal, kept as the authored text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    Var(String),
    Name(String),
    Iri(String),
    Number(String),
    Str(String),
    Bool(bool),
}

/// An expression: a term, an infix operation, or an `if` selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Term(Term),
    Binary {
        operator: String,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    If {
        condition: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
}

/// A triple pattern: the path holds the predicate chain, one element when the
/// body writes a plain predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Triple {
    pub subject: Term,
    pub path: Vec<Term>,
    pub object: Expr,
}

/// A comparison or an infix assignment, kept as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compare {
    pub operator: String,
    pub left: Expr,
    pub right: Expr,
}

/// One statement of a rule body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// A triple pattern.
    Triple(Triple),
    /// `FILTER NOT EXISTS { ... }` over the enclosed statements.
    NotExists(Vec<Statement>),
    /// A comparison or an infix assignment.
    Compare(Compare),
}

#[derive(Debug, thiserror::Error)]
pub enum SyntaxError {
    #[error("the rule body ends inside an unterminated {kind} at offset {offset}")]
    Unterminated { kind: &'static str, offset: usize },

    #[error("the rule body has an unexpected {found} at offset {offset}")]
    Unexpected { found: &'static str, offset: usize },
}

/// Read a rule body into its statements.
pub fn read_statements(body: &str) -> Result<Vec<Statement>, SyntaxError> {
    let tokens = tokenize(body)?;
    Parser::new(tokens).parse_statements()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Var(String),
    Name(String),
    Iri(String),
    Number(String),
    Str(String),
    Word(String),
    Sym(String),
}

impl Token {
    fn describe(&self) -> &'static str {
        match self {
            Token::Var(_) => "variable",
            Token::Name(_) => "prefixed name",
            Token::Iri(_) => "iri",
            Token::Number(_) => "number",
            Token::Str(_) => "string",
            Token::Word(_) => "keyword",
            Token::Sym(_) => "symbol",
        }
    }
}

const OPERATORS: &[&str] = &["<=", ">=", "!=", "=", "<", ">", "*", "/", "+", "-"];

/// A rule body as the token stream the parser reads: shy topics, quoted
/// strings, IRIs, names, numbers, and the operators the comparisons write.
fn tokenize(body: &str) -> Result<Vec<Token>, SyntaxError> {
    let chars: Vec<char> = body.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if let Some(token) = next_token(&chars, &mut index)? {
            tokens.push(token);
        }
    }
    Ok(tokens)
}

/// The token at one offset, advancing the offset past it: nothing when the
/// offset reads whitespace.
fn next_token(chars: &[char], index: &mut usize) -> Result<Option<Token>, SyntaxError> {
    let character = chars[*index];
    let token = match character {
        ' ' | '\t' | '\n' | '\r' => {
            *index += 1;
            return Ok(None);
        }
        '?' | '$' => read_variable(chars, index),
        '<' if is_iri_start(chars.get(*index + 1)) => read_iri(chars, index)?,
        '"' => read_string(chars, index)?,
        character if character.is_ascii_digit() || is_negative_number(chars, *index) => {
            read_number(chars, index)
        }
        character if character.is_alphanumeric() || character == ':' || character == '_' => {
            read_word(chars, index)
        }
        _ => read_operator(chars, index),
    };
    Ok(Some(token))
}

/// `?name` or `$name` as one variable token.
fn read_variable(chars: &[char], index: &mut usize) -> Token {
    let start = *index;
    *index += 1;
    while *index < chars.len() && is_name_char(chars[*index]) {
        *index += 1;
    }
    Token::Var(chars[start + 1..*index].iter().collect())
}

/// An IRI: forward slashes and alphanumerics after the opening bracket.
fn is_iri_start(character: Option<&char>) -> bool {
    character.is_some_and(|character| character.is_alphanumeric() || *character == '/')
}

fn is_negative_number(chars: &[char], index: usize) -> bool {
    chars[index] == '-'
        && chars
            .get(index + 1)
            .is_some_and(|next| next.is_ascii_digit())
}

/// `<https://...>` as one IRI token.
fn read_iri(chars: &[char], index: &mut usize) -> Result<Token, SyntaxError> {
    let start = *index;
    *index += 1;
    while *index < chars.len() && chars[*index] != '>' {
        *index += 1;
    }
    if *index >= chars.len() {
        return Err(SyntaxError::Unterminated {
            kind: "iri",
            offset: start,
        });
    }
    *index += 1;
    Ok(Token::Iri(chars[start..*index].iter().collect()))
}

/// `"text"` with the `^^datatype` a typed literal names.
fn read_string(chars: &[char], index: &mut usize) -> Result<Token, SyntaxError> {
    let start = *index;
    *index += 1;
    while *index < chars.len() && chars[*index] != '"' {
        *index += 1;
    }
    if *index >= chars.len() {
        return Err(SyntaxError::Unterminated {
            kind: "string",
            offset: start,
        });
    }
    *index += 1;
    while *index < chars.len() && chars[*index] == '^' {
        *index += 1;
        skip_datatype(chars, index);
    }
    Ok(Token::Str(chars[start..*index].iter().collect()))
}

/// The name a `^^` marker reads: a prefixed name or a bare one.
fn skip_datatype(chars: &[char], index: &mut usize) {
    while *index < chars.len() && (is_name_char(chars[*index]) || chars[*index] == ':') {
        *index += 1;
    }
}

/// A number: digits, a decimal point, an exponent, and the sign an exponent
/// takes.
fn read_number(chars: &[char], index: &mut usize) -> Token {
    let start = *index;
    *index += 1;
    while *index < chars.len() {
        let current = chars[*index];
        let after_exponent = current == '-'
            && chars
                .get(*index - 1)
                .is_some_and(|previous| *previous == 'e');
        if current.is_ascii_digit() || current == '.' || current == 'e' || after_exponent {
            *index += 1;
        } else {
            break;
        }
    }
    Token::Number(chars[start..*index].iter().collect())
}

/// A name, a keyword, or a `prefix:local` name.
fn read_word(chars: &[char], index: &mut usize) -> Token {
    let start = *index;
    while *index < chars.len() && (is_name_char(chars[*index]) || chars[*index] == ':') {
        *index += 1;
    }
    let word: String = chars[start..*index].iter().collect();
    if word.contains(':') {
        return Token::Name(word);
    }
    Token::Word(word)
}

/// A name character: alphanumerics, the underscore, and the hyphen an IRI or
/// a variable name carries.
fn is_name_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '-'
}

/// The operator at one offset, the longest one the body spells.
fn read_operator(chars: &[char], index: &mut usize) -> Token {
    let rest: String = chars[*index..].iter().collect();
    if let Some(operator) = OPERATORS
        .iter()
        .find(|operator| rest.starts_with(**operator))
    {
        let token = Token::Sym((*operator).to_string());
        *index += operator.chars().count();
        return token;
    }
    let token = Token::Sym(chars[*index].to_string());
    *index += 1;
    token
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, index: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn peek_sym(&self, symbol: &str) -> bool {
        matches!(self.peek(), Some(Token::Sym(found)) if found == symbol)
    }

    fn eat_sym(&mut self, symbol: &str) -> bool {
        if self.peek_sym(symbol) {
            self.index += 1;
            return true;
        }
        false
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if matches!(self.peek(), Some(Token::Word(found)) if found == word) {
            self.index += 1;
            return true;
        }
        false
    }

    fn unexpected(&self, found: &Token) -> SyntaxError {
        SyntaxError::Unexpected {
            found: found.describe(),
            offset: self.index,
        }
    }

    fn parse_statements(&mut self) -> Result<Vec<Statement>, SyntaxError> {
        let mut statements = Vec::new();
        while self.peek().is_some() && !self.peek_sym("}") {
            if self.eat_sym("{") {
                statements.extend(self.parse_statements()?);
                self.eat_sym("}");
                continue;
            }
            for statement in self.parse_statement()? {
                statements.push(statement);
            }
            if !self.eat_sym(".") {
                self.eat_sym(";");
            }
        }
        Ok(statements)
    }
    fn parse_statement(&mut self) -> Result<Vec<Statement>, SyntaxError> {
        if self.eat_word("FILTER") {
            return Ok(vec![self.parse_not_exists()?]);
        }
        let atom = self.parse_atom()?;
        let left = self.extend(atom)?;
        if let Some(operator) = self.comparison_ahead() {
            let right = self.parse_expr()?;
            return Ok(vec![Statement::Compare(Compare {
                operator,
                left,
                right,
            })]);
        }
        self.parse_pattern_statement(left)
    }

    /// A triple pattern with its object lists: the expression already read as
    /// the subject, which the caller passes back.
    fn parse_pattern_statement(&mut self, left: Expr) -> Result<Vec<Statement>, SyntaxError> {
        let subject = term_of(left);
        let path = self.parse_predicate_path()?;
        let object = self.parse_expr()?;
        let mut statements = vec![Statement::Triple(Triple {
            subject: subject.clone(),
            path,
            object,
        })];
        while self.eat_sym(";") {
            for statement in self.parse_object_list(&subject)? {
                statements.push(statement);
            }
        }
        Ok(statements)
    }

    /// The comparison operator ahead, if any, advancing past it.
    fn comparison_ahead(&mut self) -> Option<String> {
        let Token::Sym(operator) = self.peek()? else {
            return None;
        };
        if !is_comparison(operator) {
            return None;
        }
        let operator = operator.clone();
        self.index += 1;
        Some(operator)
    }

    fn path_follows(&self) -> bool {
        self.peek_sym("/")
            && matches!(
                self.tokens.get(self.index + 1),
                Some(Token::Name(_) | Token::Iri(_))
            )
    }

    /// A predicate, or a property path: `p/q` reads as a chained pattern.
    fn parse_predicate_path(&mut self) -> Result<Vec<Term>, SyntaxError> {
        let mut path = vec![term_of(self.parse_atom()?)];
        while self.path_follows() {
            self.index += 1;
            path.push(term_of(self.parse_atom()?));
        }
        Ok(path)
    }

    /// The peeked token rewound to, so a comparison read can back out.
    fn extend(&mut self, first: Expr) -> Result<Expr, SyntaxError> {
        let Some(Token::Sym(operator)) = self.peek() else {
            return Ok(first);
        };
        if !is_arithmetic(operator) {
            return Ok(first);
        }
        let operator = operator.clone();
        self.index += 1;
        let right = self.parse_expr()?;
        Ok(Expr::Binary {
            operator,
            left: Box::new(first),
            right: Box::new(right),
        })
    }

    fn parse_not_exists(&mut self) -> Result<Statement, SyntaxError> {
        if !self.eat_word("NOT") || !self.eat_word("EXISTS") || !self.eat_sym("{") {
            return Err(SyntaxError::Unexpected {
                found: "filter",
                offset: self.index,
            });
        }
        let statements = self.parse_statements()?;
        if !self.eat_sym("}") {
            return Err(SyntaxError::Unterminated {
                kind: "filter",
                offset: self.index,
            });
        }
        Ok(Statement::NotExists(statements))
    }

    fn parse_object_list(&mut self, subject: &Term) -> Result<Vec<Statement>, SyntaxError> {
        let mut statements = Vec::new();
        loop {
            let path = self.parse_predicate_path()?;
            let object = self.parse_expr()?;
            statements.push(Statement::Triple(Triple {
                subject: subject.clone(),
                path,
                object,
            }));
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(statements)
    }

    /// An expression followed by an optional comparison, as a condition reads.
    fn parse_test(&mut self) -> Result<Expr, SyntaxError> {
        let left = self.parse_expr()?;
        let Some(operator) = self.comparison_ahead() else {
            return Ok(left);
        };
        let right = self.parse_expr()?;
        Ok(Expr::Binary {
            operator,
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    fn parse_expr(&mut self) -> Result<Expr, SyntaxError> {
        if self.eat_word("if") {
            return self.parse_if();
        }
        let left = self.parse_atom()?;
        if let Some(operator) = self.arithmetic_ahead() {
            let right = self.parse_expr()?;
            return Ok(Expr::Binary {
                operator,
                left: Box::new(left),
                right: Box::new(right),
            });
        }
        Ok(left)
    }

    /// The arithmetic operator ahead, if any, advancing past it.
    fn arithmetic_ahead(&mut self) -> Option<String> {
        let Token::Sym(operator) = self.peek()? else {
            return None;
        };
        if !is_arithmetic(operator) {
            return None;
        }
        let operator = operator.clone();
        self.index += 1;
        Some(operator)
    }

    fn parse_if(&mut self) -> Result<Expr, SyntaxError> {
        if !self.eat_sym("(") {
            return Err(SyntaxError::Unexpected {
                found: "if",
                offset: self.index,
            });
        }
        let condition = self.parse_test()?;
        self.expect(",")?;
        let then = self.parse_expr()?;
        self.expect(",")?;
        let otherwise = self.parse_expr()?;
        self.expect(")")?;
        Ok(Expr::If {
            condition: Box::new(condition),
            then: Box::new(then),
            otherwise: Box::new(otherwise),
        })
    }

    /// A symbol the grammar requires at this point.
    fn expect(&mut self, symbol: &str) -> Result<(), SyntaxError> {
        if self.eat_sym(symbol) {
            return Ok(());
        }
        Err(match symbol {
            ")" => SyntaxError::Unterminated {
                kind: "if",
                offset: self.index,
            },
            _ => SyntaxError::Unexpected {
                found: "if",
                offset: self.index,
            },
        })
    }

    fn parse_atom(&mut self) -> Result<Expr, SyntaxError> {
        let token = self.peek().cloned().ok_or(SyntaxError::Unexpected {
            found: "end",
            offset: self.index,
        })?;
        let term = match &token {
            Token::Var(name) => Term::Var(name.clone()),
            Token::Name(name) => Term::Name(name.clone()),
            Token::Iri(iri) => Term::Iri(iri.clone()),
            Token::Number(number) => Term::Number(number.clone()),
            Token::Str(text) => Term::Str(text.clone()),
            Token::Word(word) if word == "a" => Term::Name("rdf:type".to_string()),
            Token::Word(word) if word == "true" || word == "false" => Term::Bool(word == "true"),
            // why: the authoring spells a bound variable without its `?`
            // marker inside an expression, so a bare word in a term position
            // reads as that variable.
            Token::Word(word) if !is_reserved(word) => Term::Var(word.clone()),
            Token::Sym(open) if open == "(" => return self.parse_group(),
            _ => return Err(self.unexpected(&token)),
        };
        self.index += 1;
        Ok(Expr::Term(term))
    }

    /// A parenthesised expression: `(base * 0.75)` or an inner test.
    fn parse_group(&mut self) -> Result<Expr, SyntaxError> {
        self.index += 1;
        let inner = self.parse_expr()?;
        self.expect(")")?;
        Ok(inner)
    }
}

/// A variable name as the evidence predicate spells it: first letter upper.
pub fn capitalised(variable: &str) -> String {
    let mut chars = variable.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// The variables a rule body reads, in order of first appearance.
pub fn variables(body: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let chars: Vec<char> = body.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '?' {
            let start = index;
            index += 1;
            while index < chars.len() && is_name_char(chars[index]) {
                index += 1;
            }
            let name: String = chars[start + 1..index].iter().collect();
            if !name.is_empty() && !seen.contains(&name) {
                seen.push(name);
            }
        } else {
            index += 1;
        }
    }
    seen
}

fn term_of(expr: Expr) -> Term {
    match expr {
        Expr::Term(term) => term,
        Expr::Binary { .. } | Expr::If { .. } => Term::Str(String::new()),
    }
}

fn is_comparison(operator: &str) -> bool {
    matches!(operator, "=" | "<" | ">" | "<=" | ">=" | "!=")
}

fn is_reserved(word: &str) -> bool {
    matches!(
        word,
        "FILTER"
            | "NOT"
            | "EXISTS"
            | "if"
            | "SELECT"
            | "DISTINCT"
            | "WHERE"
            | "GROUP"
            | "BY"
            | "AS"
            | "COUNT"
            | "SUM"
            | "MAX"
            | "MIN"
            | "AVG"
    )
}

fn is_arithmetic(operator: &str) -> bool {
    matches!(operator, "*" | "/" | "+" | "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Vec<Statement> {
        read_statements(body).expect("statements")
    }

    fn first(body: &str) -> Statement {
        read(body).into_iter().next().expect("a statement")
    }

    #[test]
    fn a_plain_pattern_reads_as_one_triple() {
        let statements = read("?slot tt:slotTier tt:B2 .");
        assert_eq!(
            statements,
            vec![Statement::Triple(Triple {
                subject: Term::Var("slot".to_string()),
                path: vec![Term::Name("tt:slotTier".to_string())],
                object: Expr::Term(Term::Name("tt:B2".to_string())),
            })]
        );
    }

    #[test]
    fn an_object_list_reads_as_one_triple_per_predicate() {
        let statements = read("?slot tt:slotTier tt:B2 ; tt:slotKind tt:Bench .");
        assert_eq!(statements.len(), 2);
        let Statement::Triple(triple) = &statements[1] else {
            panic!("a triple");
        };
        assert_eq!(triple.path, [Term::Name("tt:slotKind".to_string())]);
    }

    #[test]
    fn the_a_keyword_reads_as_the_rdf_type_predicate() {
        let Statement::Triple(triple) = first("?squad a tt:Squad .") else {
            panic!("a triple");
        };
        assert_eq!(triple.path, [Term::Name("rdf:type".to_string())]);
    }

    #[test]
    fn a_property_path_reads_as_a_predicate_chain() {
        let Statement::Triple(triple) = first("?player tt:playsIn/tt:divisionTier ?tier .") else {
            panic!("a triple");
        };
        assert_eq!(
            triple.path,
            [
                Term::Name("tt:playsIn".to_string()),
                Term::Name("tt:divisionTier".to_string())
            ]
        );
    }

    #[test]
    fn a_filter_not_exists_reads_as_one_negated_scope() {
        let Statement::NotExists(statements) =
            first("{ FILTER NOT EXISTS { ?app tt:opponentRatingAdjustedOld ?x } }")
        else {
            panic!("a negation");
        };
        assert_eq!(statements.len(), 1);
    }

    #[test]
    fn an_infix_bind_reads_as_one_comparison_statement() {
        let Statement::Compare(compare) = first("?adj - ?own = (diff)") else {
            panic!("a comparison");
        };
        assert_eq!(compare.operator, "=");
        let (
            Expr::Binary {
                operator,
                left,
                right,
            },
            Expr::Term(Term::Var(name)),
        ) = (compare.left, compare.right)
        else {
            panic!("a subtraction bound to a variable");
        };
        assert_eq!(operator, "-");
        assert_eq!(left.as_ref(), &Expr::Term(Term::Var("adj".to_string())));
        assert_eq!(right.as_ref(), &Expr::Term(Term::Var("own".to_string())));
        assert_eq!(name, "diff");
    }

    #[test]
    fn a_select_body_reads_its_variables_in_order_of_appearance() {
        assert_eq!(
            variables(
                "{ SELECT ?squad ?tier (COUNT(?slot) AS ?n) WHERE { ?squad tt:hasSlot ?slot . ?slot tt:slotTier ?tier } GROUP BY ?squad ?tier }"
            ),
            vec!["squad", "tier", "slot", "n"]
        );
    }

    #[test]
    fn an_unterminated_string_fails_naming_the_offset() {
        let error = tokenize("?s ?p \"unterminated").unwrap_err();
        assert!(
            matches!(error, SyntaxError::Unterminated { kind: "string", .. }),
            "{error}"
        );
    }

    #[test]
    fn an_unexpected_token_fails_naming_what_was_found() {
        let error = read_statements("SELECT ?x WHERE { ?s ?p ?o }").unwrap_err();
        assert!(matches!(error, SyntaxError::Unexpected { .. }), "{error}");
    }
}
