//! String operands, string methods and string formals.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// Is this expression statically known to produce a STRING value?
    /// (Literal, `string` signal, `string`-bound formal, or a nested
    /// `$sformatf`.) Conservative: false means "unknown", not "packed".
    /// §5.9 / §6.16: literals acquire textual ordering only in a string context.
    pub(super) fn expr_has_string_type_static(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::StringLiteral(_) => false,
            ExprKind::Paren(inner) => self.expr_has_string_type_static(inner),
            ExprKind::Concatenation(parts) => {
                parts.iter().any(|e| self.expr_has_string_type_static(e))
            }
            ExprKind::Replication(bx_replication) => {let exprs = &bx_replication.exprs;
                exprs.iter().any(|e| self.expr_has_string_type_static(e))
            }
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                self.expr_has_string_type_static(then_expr)
                    || self.expr_has_string_type_static(else_expr)
            }
            _ => self.expr_is_string_static(e),
        }
    }

    pub(super) fn expr_is_string_static(&self, e: &Expression) -> bool {
        if self.method_mode && self.struct_leaf(e).is_some_and(|cell| cell.width == 0) {
            return true;
        }
        match &e.kind {
            ExprKind::StringLiteral(_) => true,
            // §7.10 / §6.16: an element of a string queue / dynamic array
            // (`q[0]` on `string q[$]`), local or instance member, is a
            // string.
            ExprKind::Index { expr: base, .. } => {
                if self.local_string_coll(base) || self.member_string_coll(base) {
                    return true;
                }
                // `obj.m_q[i]`: a referenced object's string-collection
                // element is a string too (§6.16/§7.10) — the member
                // collection may be on a class other than the method's own.
                self.foreign_string_coll_member(base).is_some()
            }
            ExprKind::Paren(inner) => self.expr_is_string_static(inner),
            ExprKind::SystemCall(bx_system_call) => { let (name, args) = (&bx_system_call.name, &bx_system_call.args); match name.as_str() {
                "$sformatf" | "$psprintf" => true,
                "$__vh_real_image" | "$__vh_real_fixed" | "$__vh_os" => xezim_core::vhdl::enabled(),
                // §6.24.3: `string'(x)` compiles to a string value (ToStr).
                "$__xz_type_cast" | "$__xz_named_cast" => self.cast_arg_targets_string(args),
                _ => false,
            } },
            ExprKind::MemberAccess(bx_member_access) if self.method_mode => {let (base, member) = (&bx_member_access.expr, &bx_member_access.member);
                self.dotted_string_member(base, &member.name)
            }
            ExprKind::Ident(h) => {
                let raw = Self::hier_raw_name(h);
                if self.local_var_is_string.contains(&raw) {
                    return true;
                }
                // `d.name` spelled as one dotted identifier.
                if self.method_mode
                    && h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|seg| seg.selects.is_empty())
                    && self.dotted_string_member(&Self::dotted_head_expr(h), &h.path[1].name.name)
                {
                    return true;
                }
                // class-perf P2: a bare STRING MEMBER read is a string
                // operand in method mode (`{"top.", nm}`).
                if self.method_mode
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !self.local_var_regs.contains_key(raw.as_str())
                    && self.string_member_names.contains(raw.as_str())
                {
                    return true;
                }
                let leaf = h.path.last().map(|p| p.name.name.as_str()).unwrap_or("");
                self.string_signals
                    .is_some_and(|ss| ss.contains(&raw) || ss.contains(leaf))
            }
            ExprKind::Concatenation(parts) => {
                !parts.is_empty() && parts.iter().all(|p| self.expr_is_string_static(p))
            }
            ExprKind::Call(bx_call) => {let func = &bx_call.func;
                // class-perf P2: a CLASS-METHOD call whose method name
                // unanimously returns string (`obj.get_full_name()`,
                // bare `get_name()`, `this.get_name()`) is a string
                // operand. Name-global unanimity can never mistype a
                // non-string callee (a colliding non-string declaration
                // keeps the name out of the set and this arm declined).
                if self.method_mode {
                    let mname: Option<&str> = match &func.kind {
                        ExprKind::Ident(h) if h.path.len() >= 2 => {
                            h.path.last().map(|s| s.name.name.as_str())
                        }
                        ExprKind::Ident(h) if h.path.len() == 1 => {
                            Some(h.path[0].name.name.as_str())
                        }
                        ExprKind::MemberAccess(bx_member_access1) => { let member = &bx_member_access1.member; Some(member.name.as_str()) },
                        _ => None,
                    };
                    if let Some(m) = mname
                        && self.method_admission.as_ref().is_some_and(|facts| facts.string_returns.contains(m))
                    {
                        return true;
                    }
                }
                // `recv.substr(..)` on a member-access receiver.
                if let ExprKind::MemberAccess(bx_member_access2) = &func.kind {let (recv, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                    return matches!(member.name.as_str(), "substr" | "toupper" | "tolower")
                        && self.expr_is_string_static(recv);
                }
                let ExprKind::Ident(h) = &func.kind else {
                    return false;
                };
                // String method with a string result on a string receiver.
                if h.path.len() >= 2 {
                    let m = h.path.last().unwrap().name.name.as_str();
                    if matches!(m, "substr" | "toupper" | "tolower") {
                        let mut recv = h.clone();
                        recv.path.pop();
                        let recv_expr = Expression::new(ExprKind::Ident(Box::new(*recv)), func.span);
                        if self.expr_is_string_static(&recv_expr) {
                            return true;
                        }
                    }
                }
                // §26.3: `P::name` resolves as the inliner resolves it, not
                // by its leaf, which may be another scope's subroutine.
                let raw = Self::hier_raw_name(h);
                self.functions
                    .and_then(|f| match self.resolve_sra_callee(func) {
                        Some(name) => f.get(&name),
                        None => f
                            .get(&raw)
                            .or_else(|| raw.rsplit('.').next().and_then(|l| f.get(l))),
                    })
                    .is_some_and(|fd| {
                        matches!(
                            fd.return_type,
                            crate::ast::types::DataType::Simple {
                                kind: crate::ast::types::SimpleType::String,
                                ..
                            }
                        )
                    })
            }
            _ => false,
        }
    }

    /// Method mode: is `base.member` a string field of `base`'s declared
    /// class, read through an admitted handle chain?
    fn dotted_string_member(&self, base: &Expression, member: &str) -> bool {
        if !self.method_handle_chain_ok(base) || !self.method_instance_field_ok(base, member) {
            return false;
        }
        self.method_handle_chain_class(base).is_some_and(|class| {
            self.method_admission.as_ref().is_some_and(|admission| {
                admission
                    .instance_string_fields
                    .get(&class)
                    .is_some_and(|fields| fields.contains(member))
            })
        })
    }

    /// Method mode: is `base.member` a STRING-COLLECTION member (queue /
    /// dynamic / associative array of `string`) of `base`'s DECLARED class,
    /// read through an admitted handle chain? Mirrors `dotted_string_member`
    /// for collection members, so `obj.m_q[i]` (a referenced object's string
    /// collection element) is typed as a string by `string_cmp` instead of
    /// falling to the integral X-padded compare (§6.16/§7.10).
    fn dotted_string_coll(&self, base: &Expression, member: &str) -> bool {
        // The declared class's string-collection set already leaves out
        // statics and redeclared names; such a member is no scalar field
        // (`instance_fields`), so that set does not admit it.
        if !self.method_handle_chain_ok(base) {
            return false;
        }
        let class = self.method_handle_chain_class(base);
        class.is_some_and(|class| {
            self.method_admission.as_ref().is_some_and(|admission| {
                admission
                    .instance_string_colls
                    .get(&class)
                    .is_some_and(|colls| colls.contains(member))
            })
        })
    }

    /// If `expr` is an admitted, select-free reference to a foreign
    /// object's string-collection member (`a1.q`, `this.holder.q`), return
    /// the member name; else None. Consumes the two AST spellings a dotted
    /// collection element (`a1.q[i]`) reaches: `MemberAccess { expr: a1,
    /// member: q }` and the dotted two-segment Ident `a1.q`.
    fn foreign_string_coll_member(&self, expr: &Expression) -> Option<String> {
        match &expr.kind {
            ExprKind::MemberAccess(bx_member_access3) => { let (base, member) = (&bx_member_access3.expr, &bx_member_access3.member); self
                .dotted_string_coll(base, member.name.as_str())
                .then(|| member.name.clone()) },
            ExprKind::Ident(h)
                if self.method_mode
                    && h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|seg| seg.selects.is_empty()) =>
            {
                let base = Self::dotted_head_expr(h);
                let member = h.path[1].name.name.as_str();
                self.dotted_string_coll(&base, member)
                    .then(|| h.path[1].name.name.to_string())
            }
            _ => None,
        }
    }

    /// `recv.method(args)` where the receiver is a statically-known STRING
    /// (dotted-Ident call shape). Returns the receiver as its own Ident
    /// expression plus the method leaf, or None when the shape/typing does
    /// not match.
    pub(super) fn string_method_shape<'e>(
        &self,
        func: &'e Expression,
        span: crate::ast::Span,
    ) -> Option<(Expression, &'e str)> {
        // Two syntactic forms reach here: a dotted ident `s.getc` (the
        // elaborator's normal shape) OR a bare `MemberAccess { expr: s,
        // member: getc }` (how the method-mode loop/expression compiler
        // sees some string-verb calls). Both mean the same thing; a
        // string-typed receiver with a supported verb is a pure StrOp.
        match &func.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.len() < 2 {
                    return None;
                }
                if h.path.iter().any(|seg| !seg.selects.is_empty()) {
                    return None;
                }
                let method = h.path.last().unwrap().name.name.as_str();
                let mut recv = h.clone();
                recv.path.pop();
                let recv_expr = Expression::new(ExprKind::Ident(Box::new(*recv)), span);
                if !self.expr_is_string_static(&recv_expr) {
                    return None;
                }
                Some((recv_expr, method))
            }
            ExprKind::MemberAccess(bx_member_access4) => {let (recv, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                let recv_expr = (**recv).clone();
                // A string field read through a handle (`d.name`,
                // `p.q[i].name`) is a string receiver too.
                if let ExprKind::MemberAccess(bx_member_access5) = &recv_expr.kind
                {let (base, field) = (&bx_member_access5.expr, &bx_member_access5.member);
                    if !self.dotted_string_member(base, &field.name)
                        && !self
                            .struct_leaf(&recv_expr)
                            .is_some_and(|leaf| leaf.width == 0)
                    {
                        return None;
                    }
                    return Some((recv_expr, member.name.as_str()));
                }
                // Otherwise it must resolve as a bare string object (a
                // string signal/local/formal).
                let ExprKind::Ident(h) = &recv_expr.kind else {
                    return None;
                };
                if h.root.is_some()
                    || h.path.is_empty()
                    || h.path.iter().any(|seg| !seg.selects.is_empty())
                {
                    return None;
                }
                let method = member.name.as_str();
                if !self.expr_is_string_static(&recv_expr) {
                    return None;
                }
                Some((recv_expr, method))
            }
            _ => None,
        }
    }

    /// Compile a PURE string method call to a `StrOp`. Mutators (putc, the
    /// *toa family) are handled at statement level, not here.
    pub(super) fn compile_string_method(
        &mut self,
        func: &Expression,
        args: &[Expression],
        span: crate::ast::Span,
    ) -> Option<RegId> {
        let (recv, method) = self.string_method_shape(func, span)?;
        let (kind, nargs) = match method {
            "len" => (StrOpKind::Len, 0),
            "getc" => (StrOpKind::GetC, 1),
            "substr" => (StrOpKind::Substr, 2),
            "toupper" => (StrOpKind::ToUpper, 0),
            "tolower" => (StrOpKind::ToLower, 0),
            "compare" => (StrOpKind::Compare, 1),
            "icompare" => (StrOpKind::ICompare, 1),
            "atoi" => (StrOpKind::AToI, 0),
            "atohex" => (StrOpKind::AToHex, 0),
            "atooct" => (StrOpKind::AToOct, 0),
            "atobin" => (StrOpKind::AToBin, 0),
            _ => return None,
        };
        if args.len() != nargs {
            return None;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let mut regs: Vec<RegId> = Vec::with_capacity(1 + nargs);
        let Some(r) = self.compile_expr(&recv, 0) else {
            return None;
        };
        regs.push(r);
        for a in args {
            match self.compile_expr(a, 0) {
                Some(r) => regs.push(r),
                None => {
                    self.truncate_insns(start);
                    self.next_reg = start_reg;
                    return None;
                }
            }
        }
        let dst = self.alloc_reg();
        self.emit(Insn::StrOp(StrOpData::boxed(dst, kind, Box::new(regs))));
        Some(dst)
    }

    pub(super) fn signal_is_string_name(&self, hier: &HierarchicalIdentifier) -> bool {
        let raw = Self::hier_raw_name(hier);
        let leaf = hier.path.last().map(|p| p.name.name.as_str()).unwrap_or("");
        self.string_signals
            .is_some_and(|ss| ss.contains(&raw) || ss.contains(leaf))
    }

    /// Parse a `$sformatf` template into segments, or None when any piece
    /// falls outside the natively-supported subset (specs d/b/h/x/o/s/c and
    /// `%%`; optional `-` flag and numeric width; no `+`, no precision, no
    /// t/p/u/z/e/f/g/v). Only non-inlined method frames admit %m.
    /// The consumed-argument COUNT must be settled here
    /// so the compile arm can match it against the actual list.
    pub(super) fn parse_format_template(&self, fmt: &str) -> Option<(Vec<FmtSeg>, usize)> {
        Self::parse_template_mode(
            fmt,
            false,
            false,
            self.method_mode && self.inlining_stack.is_empty(),
        )
    }

    /// `parse_format_template`, and with `reals` also the real specs
    /// e/f/g (either case) with the `+` flag and a precision, as
    /// `FmtSeg::Real` (§21.2.1.2); the flags are then read as the AST
    /// formatter reads them, any run of `-` and `+`, and `+` or a
    /// precision on any other spec keeps the template interpreted.
    pub(super) fn parse_format_template_with(
        fmt: &str,
        reals: bool,
    ) -> Option<(Vec<FmtSeg>, usize)> {
        Self::parse_template_mode(fmt, reals, false, false)
    }

    fn parse_template_mode(
        fmt: &str,
        reals: bool,
        console: bool,
        scope: bool,
    ) -> Option<(Vec<FmtSeg>, usize)> {
        let mut segs: Vec<FmtSeg> = Vec::new();
        let mut lit = String::new();
        let mut nargs = 0usize;
        let mut chars = fmt.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '%' {
                lit.push(c);
                continue;
            }
            if scope && matches!(chars.peek(), Some('m' | 'M')) {
                chars.next();
                if !lit.is_empty() {
                    segs.push(FmtSeg::Lit(std::mem::take(&mut lit)));
                }
                segs.push(FmtSeg::Scope);
                continue;
            }
            let mut left = false;
            let mut plus = false;
            if reals {
                loop {
                    match chars.peek() {
                        Some('-') => left = true,
                        Some('+') => plus = true,
                        _ => break,
                    }
                    chars.next();
                }
            } else {
                if chars.peek() == Some(&'-') {
                    left = true;
                    chars.next();
                }
                if chars.peek() == Some(&'+') {
                    return None;
                }
            }
            let mut wstr = String::new();
            while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                wstr.push(chars.next().unwrap());
            }
            let mut precision: Option<u32> = None;
            if chars.peek() == Some(&'.') {
                if !reals {
                    return None;
                }
                chars.next();
                let mut p = String::new();
                while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                    p.push(chars.next().unwrap());
                }
                precision = Some(if p.is_empty() {
                    0
                } else {
                    p.parse::<u32>().ok()?
                });
            }
            let spec = chars.next()?;
            let width = if wstr.is_empty() {
                None
            } else {
                Some(wstr.parse::<u32>().ok()?)
            };
            if reals && matches!(spec, 'e' | 'E' | 'f' | 'F' | 'g' | 'G') {
                if !lit.is_empty() {
                    segs.push(FmtSeg::Lit(std::mem::take(&mut lit)));
                }
                segs.push(FmtSeg::Real {
                    spec,
                    width,
                    left,
                    zero: wstr.starts_with('0'),
                    plus,
                    precision,
                });
                nargs += 1;
                continue;
            }
            if plus || precision.is_some() {
                return None;
            }
            if spec == '%' {
                if left || !wstr.is_empty() {
                    return None;
                }
                lit.push('%');
                continue;
            }
            let spec_lc = spec.to_ascii_lowercase();
            if !matches!(spec_lc, 'd' | 'b' | 'h' | 'x' | 'o' | 's' | 'c')
                && !(console && spec_lc == 't')
            {
                return None;
            }
            if !lit.is_empty() {
                segs.push(FmtSeg::Lit(std::mem::take(&mut lit)));
            }
            segs.push(FmtSeg::Spec {
                scoped_clock: None,
                spec: spec_lc,
                width,
                left,
                zero: wstr.starts_with('0'),
                str_valued: false,
            });
            nargs += 1;
        }
        if !lit.is_empty() {
            segs.push(FmtSeg::Lit(lit));
        }
        Some((segs, nargs))
    }

    /// §21.3.1, §21.2.1: `$fwrite(fd, "template", args...)` /
    /// `$fdisplay(...)` as `Insn::FormatWrite` when the template is a
    /// literal `parse_format_template_with` takes (real specs included), it
    /// consumes exactly the arguments given, none of them is a string (the
    /// interpreter decides `%s` and string operands by the expression) and
    /// each compiles. The descriptor and the arguments are evaluated in
    /// source order, as the interpreter evaluates them. False, with nothing
    /// emitted, otherwise.
    pub(super) fn compile_format_write(&mut self, name: &str, args: &[Expression]) -> bool {
        let newline = match name {
            "$fwrite" => false,
            "$fdisplay" => true,
            _ => return false,
        };
        let Some(ExprKind::StringLiteral(fmt)) = args.get(1).map(|a| &a.kind) else {
            return false;
        };
        let Some((segs, nargs)) = Self::parse_format_template_with(fmt, true) else {
            return false;
        };
        if nargs != args.len() - 2
            || segs
                .iter()
                .any(|s| matches!(s, FmtSeg::Spec { spec: 's', .. }))
            || args[2..].iter().any(|a| {
                matches!(a.kind, ExprKind::StringLiteral(_) | ExprKind::Empty)
                    || self.expr_is_string_static(a)
            })
        {
            return false;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let bail = self.bail_reason;
        let regs = (|| {
            let fd = self.compile_expr(&args[0], 0)?;
            let mut arg_regs: Vec<RegId> = Vec::with_capacity(nargs);
            for a in &args[2..] {
                arg_regs.push(self.compile_expr(a, 0)?);
            }
            (!self.register_overflow).then_some((fd, arg_regs))
        })();
        let Some((fd, arg_regs)) = regs else {
            self.truncate_insns(start);
            self.next_reg = start_reg;
            self.bail_reason = bail;
            return false;
        };
        self.emit(Insn::FormatWrite(Box::new(FormatWriteData {
            fd: Some(fd),
            fmt: FormatData {
                segs,
                args: arg_regs,
            },
            newline,
        })));
        true
    }

    /// Step 8 (string formals): true if the expression mentions a
    /// STRING-typed formal anywhere. Conservative by design — any Ident
    /// node whose name matches bails the enclosing lowering, so a field
    /// access whose member name collides with a string formal just keeps
    /// the method on the AST interpreter (all-or-nothing, safe).
    /// Step 9b-ii: is `e` EXACTLY a whole string-formal Ident (`aa[name]`)?
    /// Such an index is a plain register read whose seeded byte-vector Value
    /// is byte-identical to the interpreter's local-frame read, so the
    /// member-collection element paths admit it where the general
    /// string-formal guards bail (see the `string_formal_index` relaxation).
    pub(super) fn index_is_whole_string_formal(&self, e: &Expression) -> bool {
        matches!(
            &e.kind,
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self.string_formal_names.contains(h.path[0].name.name.as_str())
        )
    }

    /// class-perf P2: is this operand string-UNSAFE at the point where an
    /// operator coerces to 1-bit (`&&`/`||`/`!`)? A string-touching operand
    /// that is ITSELF an equality compare (or `!` of one, or a `&&`/`||`
    /// of such) already reduced to 1 bit through the string-safe compare
    /// path — `parent==null && name=="__top__"` compiles. A string VALUE
    /// used directly (`s && x`) stays unsafe.
    pub(super) fn string_operand_unsafe(&self, e: &Expression) -> bool {
        use crate::ast::expr::ExprKind;
        match &e.kind {
            ExprKind::Paren(inner) => self.string_operand_unsafe(inner),
            ExprKind::Unary {
                op: crate::ast::expr::UnaryOp::LogNot,
                operand,
            } => self.string_operand_unsafe(operand),
            ExprKind::Binary { op, left, right }
                if matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Neq | BinaryOp::CaseEq | BinaryOp::CaseNeq
                ) =>
            {
                false
            }
            // Any other operator node (relational/arithmetic/logical,
            // `&&`/`||` above included) coerces its OPERANDS, not their
            // innards: recurse. A string-valued leaf still trips the base
            // case below (`s < v`, `s1 + s2` stay bailed).
            ExprKind::Binary { left, right, .. } => {
                self.string_operand_unsafe(left) || self.string_operand_unsafe(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.string_operand_unsafe(condition)
                    || self.string_operand_unsafe(then_expr)
                    || self.string_operand_unsafe(else_expr)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.string_operand_unsafe(p)),
            // A CALL is only string-unsafe through its RESULT type — a
            // string FORMAL as an argument flows by value into the callee
            // and the operator sees the (integral) return
            // (`get_report_verbosity_level(sev, id) < verbosity`). A
            // string-returning callee (`get_name()`) in a non-eq operator
            // stays unsafe.
            ExprKind::Call(_bx_call1) => self.expr_is_string_static(e),
            ExprKind::SystemCall(_bx_system_call1) => self.expr_is_string_static(e),
            _ => self.touches_string_formal(e),
        }
    }

    /// Is every string-formal use in the integral expression `e` a length
    /// query (`s[s.len()-1]`)? The length is an `int`, so such an index
    /// needs none of the string-to-integral coercion a formal's text would.
    pub(super) fn string_formal_len_only(&self, e: &Expression) -> bool {
        use crate::ast::expr::ExprKind;
        match &e.kind {
            ExprKind::Call(bx_call2) if bx_call2.args.is_empty() => { let (func, _args) = (&bx_call2.func, &bx_call2.args); match &func.kind {
                ExprKind::MemberAccess(bx_member_access6) if bx_member_access6.member.name == "len" => {let (expr, _member) = (&bx_member_access6.expr, &bx_member_access6.member);
                    matches!(&expr.kind, ExprKind::Ident(h)
                        if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty())
                        || !self.touches_string_formal(e)
                }
                _ => !self.touches_string_formal(e),
            } },
            ExprKind::Binary { left, right, .. } => {
                self.string_formal_len_only(left) && self.string_formal_len_only(right)
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.string_formal_len_only(operand)
            }
            _ => !self.touches_string_formal(e),
        }
    }

    pub(super) fn touches_string_formal(&self, e: &Expression) -> bool {
        if self.string_formal_names.is_empty() {
            return false;
        }
        use crate::ast::expr::ExprKind;
        match &e.kind {
            ExprKind::Ident(h) => {
                h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self
                        .string_formal_names
                        .contains(h.path[0].name.name.as_str())
            }
            ExprKind::Paren(inner) => { self.touches_string_formal(inner) },
            ExprKind::Unary { operand: inner, .. } => { self.touches_string_formal(inner) },
            ExprKind::MemberAccess(bx_member_access7) => { let inner = &bx_member_access7.expr; self.touches_string_formal(inner) },
            ExprKind::Index { expr: inner, .. } => { self.touches_string_formal(inner) },
            ExprKind::RangeSelect(bx_range_select) => { let inner = &bx_range_select.expr; self.touches_string_formal(inner) },
            ExprKind::Binary { left, right, .. } => {
                self.touches_string_formal(left) || self.touches_string_formal(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.touches_string_formal(condition)
                    || self.touches_string_formal(then_expr)
                    || self.touches_string_formal(else_expr)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.touches_string_formal(p)),
            ExprKind::TypedPattern { pattern, .. } => self.touches_string_formal(pattern),
            ExprKind::AssignmentPattern(items) => items.iter().any(|p| match p {
                crate::ast::expr::AssignmentPatternItem::Ordered(v) => {
                    self.touches_string_formal(v)
                }
                crate::ast::expr::AssignmentPatternItem::Named(_, v) => {
                    self.touches_string_formal(v)
                }
                crate::ast::expr::AssignmentPatternItem::Typed(_, v) => {
                    self.touches_string_formal(v)
                }
                crate::ast::expr::AssignmentPatternItem::Default(v) => {
                    self.touches_string_formal(v)
                }
                crate::ast::expr::AssignmentPatternItem::Keyed(k, v) => {
                    self.touches_string_formal(k) || self.touches_string_formal(v)
                }
            }),
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                self.touches_string_formal(count)
                    || exprs.iter().any(|p| self.touches_string_formal(p))
            }
            ExprKind::Call(bx_call3) => {let (func, args) = (&bx_call3.func, &bx_call3.args);
                self.touches_string_formal(func)
                    || args.iter().any(|a| self.touches_string_formal(a))
            }
            _ => false,
        }
    }

    /// §6.16, §6.16.3 (#1792): resolve `hier` the same way `lookup_signal_id`
    /// does and report `(signal_id, exact_in_string_signals)`.
    fn resolve_string_signal_id(&self, hier: &HierarchicalIdentifier) -> Option<(usize, bool)> {
        let set = self.string_signals?;
        if let Some(key) = self.own_pkg_key(hier) {
            let id = self.signal_name_to_id.get(key.as_str()).copied()?;
            return Some((id, set.contains(key.as_str())));
        }
        let raw = Self::hier_raw_cow(hier);
        let raw: &str = &raw;
        if !self.for_loop_var_ids.is_empty() && hier.path.len() == 1 && !raw.contains('.') {
            if let Some(&id) = self.for_loop_var_ids.get(raw) {
                return Some((id, set.contains(raw)));
            }
        }
        let rooted = hier.root.is_some();
        if !raw.contains('.') && !rooted {
            if let Some(scope) = &self.scope_hint {
                let q = format!("{}.{}", scope, raw);
                if let Some(&id) = self.signal_name_to_id.get(q.as_str()) {
                    return Some((id, set.contains(q.as_str())));
                }
            }
        }
        if let Some(&id) = self.signal_name_to_id.get(raw) {
            return Some((id, set.contains(raw)));
        }
        if !rooted {
            if let Some(scope) = &self.scope_hint {
                let q = format!("{}.{}", scope, raw);
                if let Some(&id) = self.signal_name_to_id.get(q.as_str()) {
                    return Some((id, set.contains(q.as_str())));
                }
            }
        }
        if let Some(top) = &self.top_module_name {
            if let Some(stripped) = raw
                .strip_prefix(top.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
            {
                if let Some(&id) = self.signal_name_to_id.get(stripped) {
                    return Some((id, set.contains(stripped)));
                }
            }
        }
        None
    }

    /// §6.16, §6.16.3 (#1792): classify the base of `base[index]` when it
    /// resolves to a design `string` variable:
    /// - `Some(true)`: the resolved signal itself is in `string_signals` and
    ///   uses a 1024-bit string container (safe to emit `StrOpKind::GetC`).
    /// - `Some(false)`: a 1024-bit signal whose last segment matches
    ///   `string_signals` (may be a string or a colliding 1024-bit vector;
    ///   fall back to the interpreter for this select).
    /// - `None`: not a design string variable (ordinary bit/element select).
    pub(super) fn module_string_select_base(&self, base: &Expression) -> Option<bool> {
        let ExprKind::Ident(hier) = &base.kind else {
            return None;
        };
        if !hier.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        if hier.path.len() == 1 {
            let nm = hier.path[0].name.name.as_str();
            if self.local_var_regs.contains_key(nm)
                || (self.method_mode && self.bare_member_names.contains(nm))
            {
                return None;
            }
        }
        if self.is_assoc_target(hier)
            || self.lookup_array_name(hier).is_some()
            || self.packed_elem_width_of(hier).is_some()
        {
            return None;
        }
        let Some(set) = self.string_signals else {
            let sig_id = self.lookup_signal_id(hier)?;
            if self.signal_widths.get(sig_id).copied() == Some(1024) {
                return Some(false);
            }
            return None;
        };
        let (sig_id, exact) = self.resolve_string_signal_id(hier)?;
        if self.signal_widths.get(sig_id).copied() != Some(1024) {
            return None;
        }
        if exact {
            return Some(true);
        }
        if hier
            .path
            .last()
            .is_some_and(|s| set.contains(s.name.name.as_str()))
        {
            return Some(false);
        }
        None
    }

    /// §6.16, §6.16.3, §7.4 (#1827): classify `base` in `base[index]` when
    /// `base` is an indexed element of an unpacked array/collection of strings
    /// (1 or 2 `Index` levels over an `Ident`):
    /// - `Some(true)`: known string-array element (safe to emit `StrOpKind::GetC`).
    /// - `Some(false)`: ambiguous (bare-segment match or missing string registry;
    ///   fall back to the interpreter for this select).
    /// - `None`: not a string-array element.
    pub(super) fn string_array_elem_select_base(&self, base: &Expression) -> Option<bool> {
        let mut root = base;
        let mut depth = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &root.kind {
            root = inner;
            depth += 1;
            if depth > 2 {
                return None;
            }
        }
        if depth == 0 {
            return None;
        }
        let ExprKind::Ident(hier) = &root.kind else {
            return None;
        };
        if !hier.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        if depth == 1 && hier.path.len() == 1 {
            let nm = hier.path[0].name.name.as_str();
            if let Some(bank) = self.local_array_regs.get(nm) {
                return (bank.cols.is_none() && matches!(bank.element, Some(LocalKind::Str)))
                    .then_some(true);
            }
            if self.local_coll_names.contains(nm) {
                return self.local_coll_strings.contains(nm).then_some(true);
            }
            if self.local_var_regs.contains_key(nm)
                || (self.method_mode && self.bare_member_names.contains(nm))
            {
                return None;
            }
        }
        if self.is_assoc_target(hier) || self.packed_elem_width_of(hier).is_some() {
            return None;
        }
        let (key, elem_w) = if depth == 1 {
            if self.arrays_2d_entry(hier).is_some() {
                return None;
            }
            let key = self.lookup_array_name(hier)?;
            if self.is_dynamic_collection(&key) {
                return None;
            }
            let elem_w = self
                .array_first_id
                .and_then(|m| m.get(key.as_str()))
                .and_then(|&(first, _, _)| self.signal_widths.get(first).copied())
                .or_else(|| self.arrays.get(&key).map(|&(_, _, w)| w))?;
            (key, elem_w)
        } else {
            let (key, (_, _, elem_w)) = self.arrays_2d_entry(hier)?;
            if self.is_dynamic_collection(&key) {
                return None;
            }
            (key, elem_w)
        };
        if elem_w != 1024 {
            return None;
        }
        let Some(set) = self.string_signals else {
            return Some(false);
        };
        if set.contains(key.as_str()) {
            return Some(true);
        }
        if hier
            .path
            .last()
            .is_some_and(|s| set.contains(s.name.name.as_str()))
        {
            return Some(false);
        }
        None
    }

    /// §6.16, §6.16.3 (#1829): whether `base` in `base[index]` inside a
    /// compiled class method is a scalar `string` class property (`this.s`,
    /// `o.s`, `a.b.s`, or an unshadowed bare member `s`).
    pub(super) fn string_member_select_base(&self, base: &Expression) -> bool {
        if !self.method_mode {
            return false;
        }
        match &base.kind {
            ExprKind::MemberAccess(_bx_member_access8) => { self.expr_is_string_static(base) },
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                self.expr_is_string_static(base)
            }
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !self.local_var_regs.contains_key(h.path[0].name.name.as_str())
                    && self.bare_member_names.contains(h.path[0].name.name.as_str()) =>
            {
                self.expr_is_string_static(base)
            }
            _ => false,
        }
    }

    pub(super) fn lvalue_is_string_target_static(&self, mut lhs: &Expression) -> bool {
        while let ExprKind::Paren(inner) = &lhs.kind {
            lhs = inner;
        }
        match &lhs.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let bare = h.path[0].name.name.as_str();
                if self.local_var_regs.contains_key(bare) {
                    return self.local_var_is_string.contains(bare);
                }
                if self.method_mode && self.string_member_names.contains(bare) {
                    return !self.member_string_coll(lhs);
                }
                self.lookup_signal_id(h).is_some()
                    && self.signal_is_string_name(h)
                    && self.lookup_array_name(h).is_none()
            }
            ExprKind::Ident(h) => {
                if self.method_mode
                    && h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty())
                {
                    return self.dotted_string_member(
                        &Self::dotted_head_expr(h),
                        &h.path[1].name.name,
                    );
                }
                self.lookup_signal_id(h).is_some()
                    && self.signal_is_string_name(h)
                    && h.path.last().is_some_and(|s| s.selects.is_empty())
                    && self.lookup_array_name(h).is_none()
            }
            ExprKind::MemberAccess(bx_member_access9) => {
                let (base, member) = (&bx_member_access9.expr, &bx_member_access9.member);
                // §6.16, §7.2, §23.6: in a subroutine also a string that is a
                // signal of its own, in an unpacked-struct variable, instance
                // or interface.
                (self.method_mode && self.dotted_string_member(base, &member.name))
                    || self.in_subroutine()
                        && self.member_signal(lhs).is_some_and(|(_, name)| {
                            self.string_signals.is_some_and(|s| s.contains(&name))
                        })
            }
            _ => false,
        }
    }

    /// §6.16, §6.16.3 (#1829): whether `base` in `base[index]` inside a
    /// compiled class method is a selected element of a string-collection
    /// property or local (`q[k]`, `this.q[k]`, `o.q[k]`, `lq[k]`), which
    /// declines to the interpreter so character selection reads the byte
    /// rather than a bit.
    pub(super) fn member_string_coll_elem_base(&self, base: &Expression) -> bool {
        if !self.method_mode {
            return false;
        }
        let ExprKind::Index { expr: coll, .. } = &base.kind else {
            return false;
        };
        if self.local_string_coll(coll)
            || self.member_string_coll(coll)
            || self.foreign_string_coll_member(coll).is_some()
        {
            return true;
        }
        // `this.q[k][i]` or same-class `other.q[k][i]`: `dotted_string_coll`
        // excludes `method_class`, so check `member_coll_strings` and
        // `instance_string_colls` directly for any admitted handle chain.
        let (recv, member) = match &coll.kind {
            ExprKind::MemberAccess(bx_member_access10) => {let (b, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                (std::borrow::Cow::Borrowed(b.as_ref()), member.name.as_str())
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (
                    std::borrow::Cow::Owned(Self::dotted_head_expr(h)),
                    h.path[1].name.name.as_str(),
                )
            }
            _ => return false,
        };
        if matches!(recv.kind, ExprKind::This) && self.member_coll_strings.contains(member) {
            return true;
        }
        self.method_handle_chain_ok(&recv)
            && self.method_handle_chain_class(&recv).is_some_and(|class| {
                self.method_admission.as_ref().is_some_and(|admission| {
                    admission
                        .instance_string_colls
                        .get(&class)
                        .is_some_and(|colls| colls.contains(member))
                })
            })
    }
}

impl BytecodeCompiler<'_> {
    // §21.2.1: only immediate tasks with a literal, fully supported template.
    pub(super) fn compile_console_write(&mut self, name: &str, args: &[Expression]) -> bool {
        let newline = match name {
            "$display" => true,
            "$write" => false,
            _ => return false,
        };
        let Some(ExprKind::StringLiteral(fmt)) = args.first().map(|e| &e.kind) else {
            return false;
        };
        let Some((mut segs, nargs)) = Self::parse_template_mode(fmt, false, true, false) else {
            return false;
        };
        if nargs != args.len() - 1 || args.iter().any(|e| matches!(e.kind, ExprKind::Empty)) {
            return false;
        }
        let mut clocks = Vec::new();
        let mut i = 1;
        for seg in &mut segs {
            if let FmtSeg::Spec {
                spec,
                str_valued,
                scoped_clock,
                ..
            } = seg
            {
                if *spec == 't' {
                    let ExprKind::SystemCall(c) = &args[i].kind else {
                        return false;
                    };
                    match c.name.as_str() {
                        "$time" | "$stime" if c.args.is_empty() => {}
                        "$__xz_time_at" | "$__xz_stime_at" if c.args.len() == 1 => {
                            let ExprKind::Number(n) = &c.args[0].kind else {
                                return false;
                            };
                            let crate::ast::expr::NumberLiteral::Real(unit) = &**n else {
                                return false;
                            };
                            *scoped_clock = Some((
                                *unit as i32,
                                if c.name == "$__xz_time_at" { 64 } else { 32 },
                            ));
                            clocks.push(i);
                        }
                        _ => return false,
                    }
                }
                if *spec == 's' {
                    *str_valued = self.expr_is_string_static(&args[i]);
                }
                i += 1;
            }
        }
        let start = self.insns.len();
        let reg = self.next_reg;
        let bail = self.bail_reason;
        let mut regs = Vec::with_capacity(nargs);
        for (i, arg) in args.iter().enumerate().skip(1) {
            if clocks.contains(&i) {
                continue;
            }
            let Some(r) = self.compile_expr(arg, 0) else {
                self.truncate_insns(start);
                self.next_reg = reg;
                self.bail_reason = bail;
                return false;
            };
            regs.push(r);
        }
        self.emit(Insn::FormatWrite(Box::new(FormatWriteData {
            fd: None,
            fmt: FormatData { segs, args: regs },
            newline,
        })));
        true
    }
}
