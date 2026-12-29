//! Bounded Lua data tables, never a Lua interpreter.
use std::collections::BTreeMap;
use thiserror::Error;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_VALUES: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Integer(i64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Boolean(bool),
    Number(serde_json::Number),
    Text(String),
    Table(BTreeMap<Key, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.table()?.get(&Key::Text(key.into()))
    }

    pub fn table(&self) -> Option<&BTreeMap<Key, Value>> {
        match self {
            Self::Table(value) => Some(value),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    pub fn integer(&self) -> Option<i64> {
        match self {
            Self::Number(value) => value.as_i64(),
            _ => None,
        }
    }

    pub fn identity(&self) -> Option<String> {
        match self {
            Self::Text(value) => Some(value.clone()),
            Self::Number(value) if value.is_i64() || value.is_u64() => Some(value.to_string()),
            _ => None,
        }
    }
}

#[derive(Debug, Error, PartialEq)]
#[error("目录数据不是完整有效的字面表（位置 {position}）")]
pub struct Error {
    pub position: usize,
}

pub fn parse_table(input: &str) -> Result<Value, Error> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        position: 0,
        values: 0,
    };
    if input.len() > MAX_BYTES {
        return Err(parser.error());
    }
    let value = parser.value(0)?;
    parser.space()?;
    if parser.position != input.len() || value.table().is_none() {
        return Err(parser.error());
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    values: usize,
}

impl Parser<'_> {
    fn error(&self) -> Error {
        Error {
            position: self.position,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), Error> {
        self.space()?;
        if self.peek() != Some(byte) {
            return Err(self.error());
        }
        self.position += 1;
        Ok(())
    }

    fn long_open(&self) -> Option<usize> {
        if self.peek()? != b'[' {
            return None;
        }
        let mut p = self.position + 1;
        while self.bytes.get(p) == Some(&b'=') {
            p += 1;
        }
        (self.bytes.get(p) == Some(&b'[')).then_some(p - self.position - 1)
    }

    fn long_string(&mut self, equals: usize) -> Result<Vec<u8>, Error> {
        self.position += equals + 2;
        if self.peek() == Some(b'\r') {
            self.position += 1;
            if self.peek() == Some(b'\n') {
                self.position += 1;
            }
        } else if self.peek() == Some(b'\n') {
            self.position += 1;
        }
        let start = self.position;
        while self.position < self.bytes.len() {
            if self.peek() == Some(b']')
                && self
                    .bytes
                    .get(self.position + 1..self.position + 1 + equals)
                    .is_some_and(|part| part.iter().all(|b| *b == b'='))
                && self.bytes.get(self.position + 1 + equals) == Some(&b']')
            {
                let value = self.bytes[start..self.position].to_vec();
                self.position += equals + 2;
                return Ok(value);
            }
            self.position += 1;
        }
        Err(self.error())
    }

    fn space(&mut self) -> Result<(), Error> {
        loop {
            while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                self.position += 1;
            }
            if self.bytes.get(self.position..self.position + 2) != Some(b"--") {
                return Ok(());
            }
            self.position += 2;
            if let Some(equals) = self.long_open() {
                self.long_string(equals)?;
            } else {
                while self.peek().is_some_and(|b| b != b'\n') {
                    self.position += 1;
                }
            }
        }
    }

    fn quoted(&mut self) -> Result<String, Error> {
        let quote = self.peek().ok_or_else(|| self.error())?;
        self.position += 1;
        let mut output = Vec::new();
        loop {
            let byte = self.peek().ok_or_else(|| self.error())?;
            self.position += 1;
            match byte {
                b if b == quote => break,
                b'\r' | b'\n' => return Err(self.error()),
                b'\\' => {
                    let escaped = self.peek().ok_or_else(|| self.error())?;
                    self.position += 1;
                    match escaped {
                        b'a' => output.push(7),
                        b'b' => output.push(8),
                        b'f' => output.push(12),
                        b'n' => output.push(b'\n'),
                        b'r' => output.push(b'\r'),
                        b't' => output.push(b'\t'),
                        b'v' => output.push(11),
                        b'\\' | b'\'' | b'"' => output.push(escaped),
                        b'\n' => output.push(b'\n'),
                        b'z' => {
                            while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                                self.position += 1;
                            }
                        }
                        b'x' => {
                            let end = self.position + 2;
                            let raw = self
                                .bytes
                                .get(self.position..end)
                                .ok_or_else(|| self.error())?;
                            let text = std::str::from_utf8(raw).map_err(|_| self.error())?;
                            output.push(u8::from_str_radix(text, 16).map_err(|_| self.error())?);
                            self.position = end;
                        }
                        b'0'..=b'9' => {
                            let mut value = u16::from(escaped - b'0');
                            for _ in 0..2 {
                                if let Some(b @ b'0'..=b'9') = self.peek() {
                                    value = value * 10 + u16::from(b - b'0');
                                    self.position += 1;
                                } else {
                                    break;
                                }
                            }
                            output.push(u8::try_from(value).map_err(|_| self.error())?);
                        }
                        _ => return Err(self.error()),
                    }
                }
                _ => output.push(byte),
            }
        }
        String::from_utf8(output).map_err(|_| self.error())
    }

    fn identifier(&mut self) -> Option<String> {
        let start = self.position;
        if !self
            .peek()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            return None;
        }
        self.position += 1;
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            self.position += 1;
        }
        Some(String::from_utf8_lossy(&self.bytes[start..self.position]).into_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return Err(self.error());
        }
        self.space()?;
        match self.peek() {
            Some(b'{') => self.table_value(depth),
            Some(b'\'' | b'"') => self.quoted().map(Value::Text),
            Some(b'[') => {
                let equals = self.long_open().ok_or_else(|| self.error())?;
                let bytes = self.long_string(equals)?;
                String::from_utf8(bytes)
                    .map(Value::Text)
                    .map_err(|_| self.error())
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.position;
                if self.peek() == Some(b'-') {
                    self.position += 1;
                }
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.position += 1;
                }
                if self.peek() == Some(b'.') {
                    self.position += 1;
                    while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                        self.position += 1;
                    }
                }
                if self.peek().is_some_and(|b| b == b'e' || b == b'E') {
                    self.position += 1;
                    if self.peek().is_some_and(|b| b == b'+' || b == b'-') {
                        self.position += 1;
                    }
                    while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                        self.position += 1;
                    }
                }
                let text = std::str::from_utf8(&self.bytes[start..self.position])
                    .map_err(|_| self.error())?;
                text.parse().map(Value::Number).map_err(|_| self.error())
            }
            _ => match self.identifier().as_deref() {
                Some("true") => Ok(Value::Boolean(true)),
                Some("false") => Ok(Value::Boolean(false)),
                Some("nil") => Ok(Value::Nil),
                _ => Err(self.error()),
            },
        }
    }

    fn table_value(&mut self, depth: usize) -> Result<Value, Error> {
        self.expect(b'{')?;
        let mut rows = BTreeMap::new();
        let mut index = 1;
        loop {
            self.space()?;
            if self.peek() == Some(b'}') {
                self.position += 1;
                return Ok(Value::Table(rows));
            }
            let key = if self.peek() == Some(b'[') && self.long_open().is_none() {
                self.position += 1;
                let key = match self.value(depth + 1)? {
                    Value::Text(text) => Key::Text(text),
                    Value::Number(number) => {
                        Key::Integer(number.as_i64().ok_or_else(|| self.error())?)
                    }
                    _ => return Err(self.error()),
                };
                self.expect(b']')?;
                self.expect(b'=')?;
                Some(key)
            } else {
                let start = self.position;
                let identifier = self.identifier();
                self.space()?;
                if let Some(identifier) = identifier.filter(|_| self.peek() == Some(b'=')) {
                    self.position += 1;
                    Some(Key::Text(identifier))
                } else {
                    self.position = start;
                    None
                }
            };
            let key = key.unwrap_or_else(|| {
                let key = Key::Integer(index);
                index += 1;
                key
            });
            let value = self.value(depth + 1)?;
            if rows.insert(key, value).is_some() {
                return Err(self.error());
            }
            self.space()?;
            match self.peek() {
                Some(b',' | b';') => self.position += 1,
                Some(b'}') => {}
                _ => return Err(self.error()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_comments_and_mixed_keys() {
        let value = parse_table("-- header\n{['data']={ [1]={srv_id=[[ns_300]],name='测试\\n'}, flag=true, [2]=false}, salt=[=[a]]b]=], n=-12; ratio=1.5}").unwrap();
        assert_eq!(value.get("salt").unwrap().text(), Some("a]]b"));
        assert_eq!(value.get("n").unwrap().integer(), Some(-12));
        assert_eq!(value.get("data").unwrap().table().unwrap().len(), 3);
        assert_eq!(
            parse_table("{text='\\228\\184\\173\\xE6\\x96\\x87'}")
                .unwrap()
                .get("text")
                .unwrap()
                .text(),
            Some("中文")
        );
    }

    #[test]
    fn rejects_code_duplicates_and_incomplete_data() {
        for text in [
            "",
            "{",
            "{a='unfinished}",
            "{a=[[unfinished}",
            "{a=1} call()",
            "return {}",
            "{a=1,a=2}",
            "{[1]=true,false}",
            "{a=os.execute('x')}",
            "{a=nan}",
            "{a=1 b=2}",
            "{[true]=1}",
            "{a='\\999'}",
            "{--[[ unfinished}",
        ] {
            assert!(parse_table(text).is_err(), "accepted {text}");
        }
    }

    #[test]
    fn all_prefix_truncations_of_a_complete_table_fail() {
        let input = "{data={server_list={[1]={srv_id=[[ns_300]],ip=[[127.0.0.1]],erl_port=8010,srv_name=[[区服]]}}}}";
        for (end, _) in input.char_indices().skip(1) {
            assert!(parse_table(&input[..end]).is_err());
        }
        assert!(parse_table(input).is_ok());
    }

    #[test]
    fn bounded_depth_size_and_ambiguous_keys() {
        assert!(parse_table(&format!("{}{}", "{".repeat(40), "}".repeat(40))).is_err());
        assert!(parse_table(&" ".repeat(MAX_BYTES + 1)).is_err());
        let value = parse_table("{[1]=1,['1']=2}").unwrap();
        assert_eq!(value.table().unwrap().len(), 2);
    }
}
