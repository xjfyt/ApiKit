//! Lexer for a single pasted command, with no shell, command dispatch or expansion.
//! Double quotes, single quotes and a static subset of Bash ANSI-C strings can
//! all participate in a single argument. Errors never echo pasted credentials.

pub(super) struct Word {
    pub text: String,
    pub offset: usize,
}

pub(super) fn error(offset: usize, message: &str) -> String {
    format!("cURL 第 {} 字节：{message}", offset + 1)
}

struct Scanner<'a> {
    src: &'a str,
    pos: usize,
}
impl Scanner<'_> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    // Pasting commands from a file may preserve CRLF even on macOS.
    fn join_line(&mut self) -> bool {
        if self.src[self.pos..].starts_with("\r\n") {
            self.pos += 2;
        } else if self.peek() == Some('\n') {
            self.pos += 1;
        } else {
            return false;
        }
        true
    }

    fn number(&mut self, radix: u32, max: usize) -> Result<u32, String> {
        let start = self.pos;
        let mut value = 0;
        for _ in 0..max {
            let Some(d) = self.peek().and_then(|c| c.to_digit(radix)) else {
                break;
            };
            value = value * radix + d;
            self.take();
        }
        if self.pos == start {
            return Err(error(start, "无效的转义数字"));
        }
        Ok(value)
    }

    fn ansi(&mut self, start: usize) -> Result<String, String> {
        // Octal and \xNN escapes may each contribute only part of a UTF-8 character.
        let mut raw = Vec::new();
        while let Some(c) = self.take() {
            if c == '\'' {
                return String::from_utf8(raw).map_err(|_| error(start, "转义后不是 UTF-8 文本"));
            }
            let mut buf = [0; 4];
            if c != '\\' {
                raw.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            let at = self.pos;
            let Some(esc) = self.take() else { break };
            match esc {
                '\'' | '"' | '\\' | '?' => raw.push(esc as u8),
                'n' => raw.push(b'\n'),
                'r' => raw.push(b'\r'),
                't' => raw.push(b'\t'),
                'a' => raw.push(7),
                'b' => raw.push(8),
                'e' | 'E' => raw.push(27),
                'f' => raw.push(12),
                'v' => raw.push(11),
                'x' => raw.push(self.number(16, 2)? as u8),
                '0'..='7' => {
                    self.pos = at;
                    let value = self.number(8, 3)?;
                    raw.push(u8::try_from(value).map_err(|_| error(at, "八进制转义超限"))?);
                }
                'u' | 'U' => {
                    let n = self.number(16, if esc == 'u' { 4 } else { 8 })?;
                    let ch = char::from_u32(n).ok_or_else(|| error(at, "无效的 Unicode 转义"))?;
                    raw.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => return Err(error(at, "不支持此 Bash 转义")),
            }
        }
        Err(error(start, "缺少 ANSI-C 字符串的右引号"))
    }

    fn quoted(&mut self, quote: char, start: usize, out: &mut String) -> Result<(), String> {
        while let Some(c) = self.take() {
            if c == quote {
                return Ok(());
            }
            if quote == '"' {
                match c {
                    '$' | '`' => {
                        return Err(error(
                            self.pos - 1,
                            "不展开变量或执行命令，请用单引号包裹纯文本",
                        ));
                    }
                    '\\' => {
                        if self.join_line() {
                            continue;
                        }
                        if matches!(self.peek(), Some('\\' | '"' | '$' | '`')) {
                            out.push(self.take().unwrap());
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            out.push(c);
        }
        Err(error(start, "引号没有闭合"))
    }
}

pub(super) fn split(input: &str) -> Result<Vec<Word>, String> {
    if input.len() > 2 * 1024 * 1024 {
        return Err("cURL 命令不能超过 2 MiB".into());
    }
    let mut scanner = Scanner { src: input, pos: 0 };
    let mut words = Vec::new();
    while scanner.peek().is_some() {
        if words.len() >= 8192 {
            return Err("cURL 参数过多".into());
        }
        let offset = scanner.pos;
        let mut text = String::new();
        let mut used = false;
        while let Some(c) = scanner.take() {
            let start = scanner.pos - c.len_utf8();
            match c {
                ' ' | '\t' => break,
                '\n' | '\r' if words.is_empty() && !used => break,
                '\n' | '\r' if scanner.src[scanner.pos..].trim().is_empty() => {
                    scanner.pos = scanner.src.len();
                    break;
                }
                '\n' | '\r' => return Err(error(start, "仅支持单条命令，换行请使用反斜杠续行")),
                '\\' => {
                    if scanner.join_line() {
                        continue;
                    }
                    text.push(
                        scanner
                            .take()
                            .ok_or_else(|| error(start, "反斜杠后缺少内容"))?,
                    );
                }
                '\'' | '"' => scanner.quoted(c, start, &mut text)?,
                '$' if scanner.peek() == Some('\'') => {
                    scanner.take();
                    text.push_str(&scanner.ansi(start)?);
                }
                '$' | '`' => return Err(error(start, "不展开变量或执行命令，请改用静态值")),
                '|' | '&' | ';' | '<' | '>' | '(' | ')' => {
                    return Err(error(
                        start,
                        "请用单引号包裹网址或正文，不支持 shell 控制符",
                    ));
                }
                '#' if !used => return Err(error(start, "不支持命令注释")),
                _ => text.push(c),
            }
            used = true;
        }
        if used {
            if text.contains('\0') {
                return Err(error(offset, "命令不能包含空字节"));
            }
            words.push(Word { text, offset });
        }
    }
    Ok(words)
}
