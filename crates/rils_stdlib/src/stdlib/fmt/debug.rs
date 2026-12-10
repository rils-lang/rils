//! Structural Debug punctuation shared by script formatting backends.

use super::FormatterBuffer;

struct DepthGuard<'a> {
    buffer: &'a FormatterBuffer,
    previous: usize,
}

impl Drop for DepthGuard<'_> {
    fn drop(&mut self) {
        self.buffer.set_depth(self.previous);
    }
}

impl FormatterBuffer {
    /// Writes a named record while the caller formats each borrowed field.
    pub fn write_debug_record<'a, T: 'a, E>(
        &self,
        name: &str,
        fields: impl IntoIterator<Item = (&'a str, &'a T)>,
        write: impl FnMut(&T) -> Result<(), E>,
    ) -> Result<(), E> {
        self.write_debug_fields(
            name,
            false,
            fields.into_iter().map(|(name, value)| (Some(name), value)),
            write,
        )
    }

    /// Writes a tuple variant, without the comma used by a one-element tuple value.
    pub fn write_debug_tuple<'a, T: 'a, E>(
        &self,
        name: &str,
        values: impl IntoIterator<Item = &'a T>,
        write: impl FnMut(&T) -> Result<(), E>,
    ) -> Result<(), E> {
        self.write_debug_fields(
            name,
            true,
            values.into_iter().map(|value| (None, value)),
            write,
        )
    }

    fn write_debug_fields<'a, T: 'a, E>(
        &self,
        name: &str,
        tuple: bool,
        fields: impl Iterator<Item = (Option<&'a str>, &'a T)>,
        mut write: impl FnMut(&T) -> Result<(), E>,
    ) -> Result<(), E> {
        self.write_str(name);
        self.write_str(if tuple { "(" } else { " {" });
        let depth = self.depth();
        let guard = DepthGuard {
            buffer: self,
            previous: depth,
        };
        self.set_depth(depth + 1);
        let mut empty = true;
        for (index, (field, value)) in fields.enumerate() {
            empty = false;
            if self.alternate() {
                self.write_str("\n");
                self.write_str(&"    ".repeat(depth + 1));
            } else if index > 0 {
                self.write_str(", ");
            } else if !tuple {
                self.write_str(" ");
            }
            if let Some(field) = field {
                self.write_str(field);
                self.write_str(": ");
            }
            write(value)?;
            if self.alternate() {
                self.write_str(",");
            }
        }
        drop(guard);
        if self.alternate() && !empty {
            self.write_str("\n");
            self.write_str(&"    ".repeat(depth));
        } else if !tuple && !empty {
            self.write_str(" ");
        }
        self.write_str(if tuple { ")" } else { "}" });
        Ok(())
    }

    /// Writes a bracketed sequence (`[a, b]`) with optional alternate pretty-printing.
    pub fn write_debug_list<I, T, E>(
        &self,
        items: I,
        write: impl FnMut(T) -> Result<(), E>,
    ) -> Result<(), E>
    where
        I: IntoIterator<Item = T>,
    {
        self.write_debug_delimited("[", "]", items, write)
    }

    /// Writes a braced set (`{a, b}`) with optional alternate pretty-printing.
    pub fn write_debug_set<I, T, E>(
        &self,
        items: I,
        write: impl FnMut(T) -> Result<(), E>,
    ) -> Result<(), E>
    where
        I: IntoIterator<Item = T>,
    {
        self.write_debug_delimited("{", "}", items, write)
    }

    /// Writes a braced map (`{k1: v1, k2: v2}`) with optional alternate pretty-printing.
    pub fn write_debug_map<I, T, E>(
        &self,
        entries: I,
        mut write_entry: impl FnMut(T, &mut dyn FnMut(&str)) -> Result<(), E>,
    ) -> Result<(), E>
    where
        I: IntoIterator<Item = T>,
    {
        self.write_debug_delimited("{", "}", entries, |entry| {
            let mut sep = |text: &str| self.write_str(text);
            write_entry(entry, &mut sep)
        })
    }

    fn write_debug_delimited<I, T, E>(
        &self,
        open: &str,
        close: &str,
        items: I,
        mut write: impl FnMut(T) -> Result<(), E>,
    ) -> Result<(), E>
    where
        I: IntoIterator<Item = T>,
    {
        self.write_str(open);
        let depth = self.depth();
        let guard = DepthGuard {
            buffer: self,
            previous: depth,
        };
        self.set_depth(depth + 1);
        let mut empty = true;
        for (index, item) in items.into_iter().enumerate() {
            empty = false;
            if self.alternate() {
                self.write_str("\n");
                self.write_str(&"    ".repeat(depth + 1));
            } else if index > 0 {
                self.write_str(", ");
            }
            write(item)?;
            if self.alternate() {
                self.write_str(",");
            }
        }
        drop(guard);
        if self.alternate() && !empty {
            self.write_str("\n");
            self.write_str(&"    ".repeat(depth));
        }
        self.write_str(close);
        Ok(())
    }
}
