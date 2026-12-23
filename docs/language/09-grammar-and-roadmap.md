# 语法摘要

[← 返回语言手册目录](README.md)

## 简化语法

```ebnf
program     = moduleStatement* EOF ;
moduleStatement = itemDecl | blockStatement ;
itemDecl    = attribute* visibility? (macroDecl | constDecl | staticDecl | fnDecl
            | structDecl | enumDecl | implDecl | traitDecl
            | typeAlias | moduleDecl | useDecl) ;
visibility  = "pub" ("(" ("crate" | "super" | "self" | "in" path) ")")? ;
attribute   = "#" "[" "derive" "(" IDENT ("," IDENT)* ","? ")" "]" ;
blockStatement = letDecl | constDecl | staticDecl | fnDecl | whileStmt | loopStmt
               | forStmt | returnStmt | breakStmt | continueStmt | exprStmt ;
letDecl     = "let" "mut"? IDENT (":" type)? "=" expression ";" ;
constDecl   = "const" IDENT ":" type "=" expression ";" ;
staticDecl  = "static" "mut"? IDENT ":" type "=" expression ";" ;
moduleDecl  = "mod" IDENT (";" | "{" itemDecl* "}") ;
useDecl     = "use" useTree ";" ;
useTree     = path ("as" IDENT)?
            | path "::" "*"
            | path? "::"? "{" useTree ("," useTree)* ","? "}" ;
path        = pathRoot? IDENT ("::" pathSegment)* ;
pathRoot    = ("crate" | "self" | "super") "::" ;
pathSegment = IDENT | "self" | "super" ;
fnDecl      = "fn" IDENT genericParams?
              "(" parameters? ")" ("->" type)? block ;
macroDecl   = legacyMacroDecl | branchingMacroDecl ;
legacyMacroDecl = "macro" IDENT "(" macroParams? ")"
                  "{" macroTokens* "}" ;
macroParams = macroParam ("," macroParam)* ;
macroParam  = "$" IDENT ;
branchingMacroDecl = "macro" IDENT "{" macroArm+ "}" ;
macroArm    = "(" macroMatcher* ")" "=>"
              "{" macroTokens* "}" ("," | ";")? ;
macroMatcher = macroCapture | macroRepeat | TOKEN ;
macroCapture = "$" IDENT ":" ("expr" | "lit" | "ident") ;
macroRepeat = "$(" macroMatcher* ")" TOKEN? ("*" | "+") ;
genericParams = "<" genericParam ("," genericParam)* ","? ">" ;
genericParam = "const" IDENT ":" "usize"
             | IDENT (":" traitBounds)? ("=" type)? ;
traitBounds = traitBound ("+" traitBound)* ;
traitBound  = path ("<" traitBoundArg ("," traitBoundArg)* ","? ">")? ;
traitBoundArg = IDENT "=" type | type ;
parameters  = parameter ("," parameter)* ","? ;
parameter   = receiver | "mut"? IDENT (":" type)? ;
receiver    = "self" | "mut" "self" | "&" "self" | "&" "mut" "self" ;
type        = "&" "str"
            | "&" "mut"? (type | "[" type "]")
            | "()" | "bool" | "char" | integerType | floatType | "string"
            | "function"
            | "(" type "," (type ",")* ")"
            | "[" type ";" (INTEGER | IDENT) "]"
            | "fn" "(" (type ("," type)* ","?)? ")" "->" type
            | path ("<" type ("," type)* ","? ">")?
            | "<" type "as" type ">" "::" IDENT
              ("<" type ("," type)* ","? ">")? ;
integerType = "i8" | "i16" | "i32" | "i64" | "i128" | "isize"
            | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" ;
floatType   = "f32" | "f64" ;
typeAlias   = "type" IDENT genericParams? "=" type ";" ;
structDecl  = "struct" IDENT genericParams? (";" | "{" namedFields? "}") ;
enumDecl    = "enum" IDENT genericParams? "{"
              enumVariant ("," enumVariant)* ","? "}" ;
enumVariant = IDENT
            | IDENT "(" (type ("," type)* ","?)? ")"
            | IDENT "{" namedFields? "}" ;
namedFields = namedField ("," namedField)* ","? ;
namedField  = visibility? IDENT ":" type ;
traitDecl   = "trait" IDENT genericParams? (":" traitBounds)? "{"
              (traitMethod | associatedType)* "}" ;
traitMethod = "fn" IDENT genericParams?
              "(" parameters? ")" ("->" type)? (";" | block) ;
associatedType = "type" IDENT genericParams? ("=" type)? ";" ;
implDecl    = "impl" genericParams?
              (type | type "for" type) "{"
              (visibility? fnDecl | associatedType)* "}" ;
whileStmt   = "while" expression block ;
loopStmt    = "loop" block ;
forStmt     = "for" IDENT "in" expression block ;
returnStmt  = "return" expression? ";"? ;
breakStmt   = "break" expression? ";"? ;
continueStmt = "continue" ";" ;
block       = "{" blockStatement* "}" ;

expression  = assignment ;
assignment  = range ("=" assignment)? ;
range       = logicOr (".." logicOr)? ;
logicOr     = logicAnd ("||" logicAnd)* ;
logicAnd    = equality ("&&" equality)* ;
equality    = comparison (("==" | "!=") comparison)* ;
comparison  = term (("<" | "<=" | ">" | ">=") term)* ;
term        = factor (("+" | "-") factor)* ;
factor      = castExpr (("*" | "/" | "%") castExpr)* ;
castExpr    = unary ("as" integerType)* ;
unary       = ("!" | "-" | "*" | "&" "mut"?) unary | call ;
call        = primary
              ("(" arguments? ")" | "." (IDENT | INTEGER)
              | "::" "<" type ("," type)* ","? ">"
              | "[" expression "]" | "?" | recordFields)* ;
recordFields = "{" IDENT ":" expression
               ("," IDENT ":" expression)* ","? "}" ;
primary     = literal | path | macroInvocation | "()" | "(" expression ")"
            | "(" expression "," (expression ",")* ")"
            | "[" (expression ("," expression)* ","? | expression ";" expression)? "]"
            | "<" type "as" type ">" "::" IDENT
            | block | ifExpr | matchExpr ;
macroInvocation = IDENT "!" "(" macroArguments? ")" ;
macroArguments  = macroTokens ("," macroTokens)* ;
macroTokens     = /* 保持括号与花括号平衡的任意 token 序列 */ ;
ifExpr      = "if" expression block ("else" (ifExpr | block))? ;
matchExpr   = "match" expression "{"
              matchArm (","? matchArm)* ","? "}" ;
matchArm    = pattern "=>" expression ;
pattern     = "_" | literal | "-" numericLiteral | "()"
            | path ("(" patterns? ")" | "{" recordPatterns "}")?
            | "(" pattern ")" ;
```
