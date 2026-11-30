use super::{
    duplicate, CollectionDecl, CollectionOp, CollectionWrite, Expr, Parser, Span, Stmt,
    SyntaxError, TokenKind, R,
};

impl Parser<'_> {
    pub(super) fn implicit_collection_key(
        &mut self,
        list: &Expr,
        item: &str,
        span: Span,
    ) -> Option<Expr> {
        let Expr::Ident(name, at) = list else {
            return None;
        };
        let declared = self
            .names
            .collections
            .as_ref()
            .and_then(|syntax| syntax.declarations.iter().find(|decl| &decl.name == name));
        let key = if let Some(decl) = declared {
            decl.key.clone()
        } else {
            // An omitted key can also name a declaration later in this file.
            // Ordinary keyed repeats take the usual parser path.
            self.tokens[self.pos..].windows(6).find_map(|header| {
                let [word, ident, colon, shape, key, field] = header else {
                    return None;
                };
                let TokenKind::Ident(field) = &field.kind else {
                    return None;
                };
                (word.span.col == 1
                    && matches!(&word.kind, TokenKind::Ident(w) if w == "collection")
                    && matches!(&ident.kind, TokenKind::Ident(n) if n == name)
                    && colon.kind == TokenKind::Punct(":")
                    && matches!(shape.kind, TokenKind::Ident(_))
                    && matches!(&key.kind, TokenKind::Ident(k) if k == "key"))
                .then(|| field.clone())
            })?
        };
        self.names
            .collections
            .get_or_insert_with(Box::default)
            .reads
            .push(*at);
        Some(Expr::Member(
            Box::new(Expr::Ident(item.into(), span)),
            key,
            at.token(),
        ))
    }

    pub(super) fn at_write(&self) -> bool {
        self.at_ident("write")
            && matches!(self.peek2(), TokenKind::Ident(name) if !super::is_reserved(name))
            && matches!(
                self.tokens.get(self.pos + 2).map(|token| &token.kind),
                Some(TokenKind::Punct("." | "="))
            )
    }

    pub(super) fn at_view_write(&self) -> bool {
        if !self.at_write() {
            return false;
        }
        let start = self.pos
            + if self.tokens[self.pos + 2].kind == TokenKind::Punct("=") {
                3
            } else {
                1
            };
        matches!(
            self.tokens.get(start..start + 4),
            Some([target, dot, operation, open])
                if matches!(target.kind, TokenKind::Ident(_))
                    && dot.kind == TokenKind::Punct(".")
                    && matches!(operation.kind, TokenKind::Ident(_))
                    && open.kind == TokenKind::Punct("(")
        )
    }

    pub(super) fn write_outside_action<T>(&self) -> R<T> {
        self.err(
            "syntax-write-outside-action",
            "put the collection write inside an action",
        )
    }

    pub(super) fn collection_write(&mut self, action: Span) -> R<Stmt> {
        let span = self.expect_word("write")?;
        let first = self.ident()?;
        let (result, (target, target_span)) = if self.eat_punct("=") {
            (Some(first), self.ident()?)
        } else {
            (None, first)
        };
        self.expect_punct(".")?;
        let op = match self.peek_kind() {
            TokenKind::Ident(word) if word == "add" => CollectionOp::Add,
            TokenKind::Ident(word) if word == "put" => CollectionOp::Put,
            TokenKind::Ident(word) if word == "remove" => CollectionOp::Remove,
            _ => {
                return self.err(
                    "syntax-collection-operation",
                    "use `add`, `put` or `remove`",
                )
            }
        };
        let (operation, _) = self.ident()?;
        self.expect_punct("(")?;
        let args = self.call_args()?;
        if self.at_ident("then") || self.at_ident("else") {
            return self.write_continuation_error();
        }
        self.newline()?;
        if matches!(self.peek_kind(), TokenKind::Indent)
            && matches!(self.peek2(), TokenKind::Ident(word) if word == "then" || word == "else")
        {
            self.next();
            return self.write_continuation_error();
        }
        self.record_extent(span);
        let name = format!("{target}.{operation}");
        self.names
            .collections
            .get_or_insert_with(Box::default)
            .writes
            .insert(
                span,
                CollectionWrite {
                    action,
                    target,
                    target_span,
                    op,
                    result,
                },
            );
        // Reuse the call-shaped argument tree so expansion can substitute arguments.
        Ok(Stmt::Command { name, args, span })
    }

    fn write_continuation_error<T>(&self) -> R<T> {
        self.err(
            "syntax-write-continuation",
            "read a named write's status with `pending(result)` or `failed(result)` after `write result = …`",
        )
    }

    pub(super) fn collection(&mut self) -> R<()> {
        let span = self.expect_word("collection")?;
        let name = self.named_ident(span)?;
        self.expect_punct(":")?;
        let (shape, shape_span) = self.ident()?;
        self.expect_word("key")?;
        let (key, key_span) = self.ident()?;
        if !self.at_ident("origin") {
            return self.err(
                "syntax-collection-authority",
                "this collection requires `origin` authority",
            );
        }
        let origin_span = self.expect_word("origin")?;
        self.newline()?;
        let rows = self.required_block(span, "collection", |p| {
            let row = p.expect_word("order")?;
            p.expect_punct("(")?;
            let (field, at) = p.ident()?;
            p.expect_punct(")")?;
            p.newline()?;
            if field != key {
                return Err(SyntaxError {
                    id: "syntax-collection-order-key",
                    message: format!("order the collection by its key: `order ({key})`"),
                    span: at,
                });
            }
            Ok((field, row))
        })?;
        let mut rows = rows.into_iter();
        let (order, order_span) = rows.next().expect("required block has an order");
        if let Some((_, second)) = rows.next() {
            return duplicate("collection order", &name, second, order_span);
        }
        self.record_extent(span);
        let declarations = &mut self
            .names
            .collections
            .get_or_insert_with(Box::default)
            .declarations;
        if let Some(first) = declarations.iter().find(|prior| prior.name == name) {
            return duplicate("collection", &name, span, first.span);
        }
        declarations.push(CollectionDecl {
            name,
            shape,
            shape_span,
            key,
            order,
            order_span,
            span,
            origin_span,
            key_span,
        });
        Ok(())
    }
}
