//! Tests of the `re` module. `texlua` does not ship `re`, so the expected
//! values come from the examples and the syntax table of the `re`
//! documentation.

fn lua() -> mlua::Lua {
    let lua = mlua::Lua::new();
    retex_lpeg::install(&lua).expect("install lpeg");
    retex_lpeg::install_re(&lua).expect("install re");
    lua
}

fn check(code: &str) {
    let lua = lua();
    let src = format!(
        r#"
        local re = require "re"
        local lpeg = lpeg
        local function eq(a, b, msg)
          if a ~= b then error((msg or "") .. ": expected " .. tostring(b) .. ", got " .. tostring(a), 2) end
        end
        local function seq(t, u, msg)
          eq(#t, #u, msg)
          for i = 1, #u do
            if type(u[i]) == "table" then seq(t[i], u[i], msg) else eq(t[i], u[i], msg) end
          end
        end
        {code}
        "#
    );
    if let Err(e) = lua.load(&src).set_name("=re-test").exec() {
        panic!("{e}");
    }
}

#[test]
fn loaded() {
    check(r#"eq(package.loaded.re, re) eq(type(re.compile), "function")"#);
}

#[test]
fn documented_examples() {
    check(
        r#"
        local a, b = re.find("the number 423 is odd", "[0-9]+")
        eq(a, 12) eq(b, 14)
        seq({ re.match("the number 423 is odd", "({%a+} / .)*") }, { "the", "number", "is", "odd" })
        eq(re.match("the number 423 is odd", "s <- {%d+} / . s"), "423")
        eq(re.gsub("hello World", "[aeiou]", "."), "h.ll. W.rld")
        local b = re.compile[[  balanced <- "(" ([^()] / balanced)* ")"  ]]
        eq(b:match("(a(b)c)"), 8) eq(b:match("(a(b"), nil)
        local rev = re.compile[[ R <- (!.) -> '' / ({.} R) -> '%2%1']]
        eq(rev:match"0123456789", "9876543210")
        local record = re.compile[[
          record <- {| field (',' field)* |} (%nl / !.)
          field <- escaped / nonescaped
          nonescaped <- { [^,"%nl]* }
          escaped <- '"' {~ ([^"] / '""' -> '"')* ~} '"'
        ]]
        seq(record:match('a,"b,c","d""e",f'), { "a", "b,c", 'd"e', "f" })
        local c = re.compile([[
          longstring <- ('[' {:eq: '='* :} '[' close)
          close <- ']' =eq ']' / . close
        ]])
        eq(c:match'[==[]]===]]]]==]===[]', 17)
        local p = re.compile[[
          listname <- {| (name s)* |}
          name <- {| {[a-z][a-z]*} |}
          s <- %s*
        ]]
        seq(p:match("hi hello bye"), { { "hi" }, { "hello" }, { "bye" } })
        local x = re.compile[[
          listname <- {| {:tag: '' -> 'list':} (name s)* |}
          name <- {| {:tag: '' -> 'id':} {[a-z][a-z]*} |}
          s <- ' '*
        ]]
        local t = x:match("hi hello bye")
        eq(t.tag, "list") eq(t[2].tag, "id") eq(t[2][1], "hello")
        local m = re.compile[[
          text <- {~ item* ~}
          item <- macro / [^()] / '(' item* ')'
          arg <- ' '* {~ (!',' item)* ~}
          args <- '(' arg (',' arg)* ')'
          -- now we define some macros
          macro <- ('apply' args) -> '%1(%2)'
                 / ('add' args) -> '%1 + %2'
                 / ('mul' args) -> '%1 * %2'
        ]]
        eq(m:match"add(mul(a,b), apply(f,x))", "a * b + f(x)")
        local self = [=[
          pattern         <- exp !.
          exp             <- S (grammar / alternative)
          alternative     <- seq ('/' S seq)*
          seq             <- prefix*
          prefix          <- '&' S prefix / '!' S prefix / suffix
          suffix          <- primary S (([+*?]
                                      / '^' [+-]? num
                                      / '->' S (string / '{}' / name)
                                      / '=>' S name) S)*
          primary         <- '(' exp ')' / string / class / defined
                           / '{:' (name ':')? exp ':}'
                           / '=' name
                           / '{}'
                           / '{~' exp '~}'
                           / '{|' exp '|}'
                           / '{' exp '}'
                           / '.'
                           / name S !arrow
                           / '<' name '>'          -- old-style non terminals
          grammar         <- definition+
          definition      <- name S arrow exp
          class           <- '[' '^'? item (!']' item)* ']'
          item            <- defined / range / .
          range           <- . '-' [^]]
          S               <- (%s / '--' [^%nl]*)*   -- spaces and comments
          name            <- [A-Za-z_][A-Za-z0-9_]*
          arrow           <- '<-'
          num             <- [0-9]+
          string          <- '"' [^"]* '"' / "'" [^']* "'"
          defined         <- '%' name
        ]=]
        eq(re.match(self, self), #self + 1)
        "#,
    );
}

#[test]
fn syntax_table() {
    check(
        r#"
        local function m(p, s, ...) return re.compile(p, ...):match(s) end
        eq(m("('a')", "a"), 2)
        eq(m("&'a' .", "a"), 2) eq(m("&'a' .", "b"), nil)
        eq(m("!'a' .", "b"), 2) eq(m("!'a' .", "a"), nil)
        eq(m("'a' 'b'", "ab"), 3)
        eq(m("'a' / 'b'", "b"), 2)
        eq(m("'a'?", "b"), 1) eq(m("'a'*", "aaa"), 4) eq(m("'a'+", ""), nil)
        eq(m("'a'^2", "aaa"), 3) eq(m("'a'^2", "a"), nil)
        eq(m("'a'^+2", "aaaa"), 5) eq(m("'a'^+2", "a"), nil)
        eq(m("'a'^-2", "aaaa"), 3)
        eq(m('"x"', "x"), 2)
        eq(m("[a-c]+", "abcd"), 4) eq(m("[^a-c]", "a"), nil) eq(m("[^a-c]", "d"), 2)
        eq(m("[]a]", "]"), 2) eq(m("[a-]", "-"), 2) eq(m("[%d]+", "123x"), 4)
        eq(m(".", ""), nil) eq(m("..", "ab"), 3)
        eq(m("%d+", "42"), 3) eq(m("%D", "4"), nil) eq(m("%w%s%p", "a ."), 4)
        eq(m("%nl", "\n"), 2) eq(m("%alpha+", "abc1"), 4)
        eq(m("%x", "q", { x = lpeg.P"q" }), 2)
        eq(m("{}", "abc"), 1)
        eq(m("{'ab'}", "abc"), "ab")
        seq({ m("{: {'a'} {'b'} :}", "ab") }, { "a", "b" })
        eq(m("{:k: 'a' :} =k", "aa"), 3)
        eq(m("{~ ('a' -> 'b' / .)* ~}", "banana"), "bbnbnb")
        seq(m("{| {.}* |}", "xyz"), { "x", "y", "z" })
        eq(m("{.} -> '<%1>'", "q"), "<q>")
        eq(m("({.} {.}) -> 2", "xy"), "y")
        eq(m(". -> f", "a", { f = string.upper }), "A")
        eq(m("{.} -> t", "a", { t = { a = 10 } }), 10)
        seq(m("({.}*) -> {}", "ab"), { "a", "b" })
        eq(m(". => f", "ab", { f = function(s, i) return i + 1 end }), 3)
        eq(m("({%d} ({%d})*) ~> f", "123", { f = function(a, b) return a + b end }), 6)
        eq(m("a <- 'x' b  b <- 'y'", "xy"), 3)
        eq(pcall(re.compile, "<a> <- 'x'"), false)
        eq(m("a <- 'x' <b>  b <- 'y'", "xy"), 3)
        eq(m("'a' -- comment\n 'b'", "ab"), 3)
        "#,
    );
}

#[test]
fn functions_and_errors() {
    check(
        r#"
        eq(re.find("abc", "'c'"), 3)
        eq(re.find("abc", "'x'"), nil)
        eq(re.find("abcabc", "'b'", 3), 5)
        local a, b = re.find("abc", "")
        eq(a, 1) eq(b, 0)
        eq(re.gsub("abc", ".", { a = "1", b = "2" }), "12c")
        eq(re.gsub("abc", "{.}", function(c) return c:upper() end), "ABC")
        eq(re.match("abc", ".", 3), 4)
        local p = lpeg.P"z"
        eq(re.compile(p), p)
        re.updatelocale()
        eq(re.match("a1", "%a %d"), 3)
        local ok, err = pcall(re.compile, "'a' )")
        eq(ok, false) eq(err:find("pattern error near") ~= nil, true, err)
        ok, err = pcall(re.compile, "%undefinedname")
        eq(ok, false) eq(err:find("undefined name: undefinedname") ~= nil, true, err)
        ok, err = pcall(re.compile, "a <- 'x'  a <- 'y'")
        eq(ok, false) eq(err:find("already defined") ~= nil, true, err)
        "#,
    );
}
