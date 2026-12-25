//! Programmable logic array tasks (IEEE 1800-2023 §20.16):
//! `$sync$and$array`, `$async$nor$plane` and the 14 others.
use super::*;
use crate::ast::Span;
use crate::ast::stmt::{EventControl, EventExpr, TimingControl};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pla {
    /// Evaluated again whenever an input or the personality changes.
    is_async: bool,
    /// `or` and `nor`, else `and` and `nand`.
    or: bool,
    inverted: bool,
    /// The personality is in the plane format (§20.16.4).
    plane: bool,
}

impl Pla {
    /// The task a `$sync$...` or `$async$...` name stands for.
    pub(super) fn parse(name: &str) -> Option<Self> {
        let mut parts = name.strip_prefix('$')?.split('$');
        let is_async = match parts.next()? {
            "sync" => false,
            "async" => true,
            _ => return None,
        };
        let (or, inverted) = match parts.next()? {
            "and" => (false, false),
            "nand" => (false, true),
            "or" => (true, false),
            "nor" => (true, true),
            _ => return None,
        };
        let plane = match parts.next()? {
            "array" => false,
            "plane" => true,
            _ => return None,
        };
        parts.next().is_none().then_some(Pla {
            is_async,
            or,
            inverted,
            plane,
        })
    }

    /// The term an input gives under its personality bit; `None` when the
    /// bit leaves the input out.
    fn term(self, personality: LogicBit, input: LogicBit) -> Option<LogicBit> {
        let known = if input == LogicBit::Z { LogicBit::X } else { input };
        match personality {
            LogicBit::One => Some(known),
            LogicBit::Zero if self.plane => Some(not(known)),
            LogicBit::Zero | LogicBit::Z => None,
            LogicBit::X => Some(LogicBit::X),
        }
    }

    /// One output: the terms of a personality word and the inputs, both
    /// from the left.
    fn output(self, terms: impl Iterator<Item = (LogicBit, LogicBit)>) -> LogicBit {
        // The value that decides the result alone.
        let decides = if self.or { LogicBit::One } else { LogicBit::Zero };
        let mut out = not(decides);
        for t in terms.filter_map(|(p, i)| self.term(p, i)) {
            if t == decides {
                out = decides;
                break;
            }
            if t == LogicBit::X {
                out = LogicBit::X;
            }
        }
        if self.inverted { not(out) } else { out }
    }
}

fn not(b: LogicBit) -> LogicBit {
    match b {
        LogicBit::Zero => LogicBit::One,
        LogicBit::One => LogicBit::Zero,
        _ => LogicBit::X,
    }
}

impl Simulator {
    pub(super) fn pla_task(&mut self, pla: Pla, name: &str, args: &[Expression]) {
        let [mem, inputs, outputs] = args else {
            self.emit_severity_text(
                "Error",
                &format!("{name}: a memory, the input terms and the output terms are required"),
            );
            return;
        };
        let Some(target) = self.memory_task_target(name, mem) else {
            return;
        };
        if target.assoc {
            let msg = format!("Warning: {name} needs a memory with fixed bounds");
            self.warn_system_task_once(name, &msg);
            return;
        }
        // The first word is the left one, as is the first output term.
        let (left, right) = (target.lo as i64, target.hi as i64);
        let step = if left <= right { 1 } else { -1 };
        let words: Vec<Expression> = (0..=left.abs_diff(right) as i64)
            .map(|k| {
                let i = left + step * k;
                Expression::new(
                    ExprKind::Index {
                        expr: Box::new(mem.clone()),
                        index: Box::new(Self::int_literal_expr(i, mem.span)),
                    },
                    mem.span,
                )
            })
            .collect();
        self.pla_evaluate(pla, name, &words, inputs, outputs);
        if pla.is_async {
            self.pla_watch(name, args, words);
        }
    }

    fn pla_evaluate(
        &mut self,
        pla: Pla,
        name: &str,
        words: &[Expression],
        inputs: &Expression,
        outputs: &Expression,
    ) {
        let input = self.eval_expr(inputs);
        let width = self.infer_lhs_width(outputs) as usize;
        if width != words.len() {
            let msg = format!(
                "Warning: {name}: the memory has {} words for {width} output terms",
                words.len()
            );
            self.warn_system_task_once(name, &msg);
        }
        let n = input.width as usize;
        let mut result = Value::zero(width as u32);
        // Terms and words correspond from the left.
        for (k, word) in words.iter().take(width).enumerate() {
            let word = self.eval_expr(word);
            let w = word.width as usize;
            let bits =
                (1..=n.min(w)).map(|i| (word.get_bit(w - i), input.get_bit(n - i)));
            result.set_bit(width - 1 - k, pla.output(bits));
        }
        self.assign_value(outputs, &result);
    }

    /// Start the process that evaluates an asynchronous array again at each
    /// change, once for a call in the source: `forever begin $sync...; @(the
    /// inputs or a word of the memory); end`. It belongs to no other process,
    /// so `wait fork` and `disable fork` leave it alone.
    fn pla_watch(&mut self, name: &str, args: &[Expression], words: Vec<Expression>) {
        let span = args[0].span;
        let scope = self.running_instance_scope().to_string();
        if !self.pla_calls.insert((scope.clone(), span.start)) {
            return;
        }
        let evaluate = Statement::new(
            StatementKind::Expr(Expression::new(
                ExprKind::SystemCall(Box::new(crate::ast::expr::SystemCallData {
                    name: name.replacen("$async", "$sync", 1),
                    args: args.to_vec(),
                })),
                span,
            )),
            span,
        );
        let events = std::iter::once(args[1].clone())
            .chain(words)
            .map(|expr| EventExpr {
                edge: None,
                expr,
                iff: None,
                span,
            })
            .collect();
        let null = |span: Span| Statement::new(StatementKind::Null, span);
        let wait = Statement::new(
            StatementKind::TimingControl {
                control: TimingControl::Event(EventControl::EventExpr(events)),
                stmt: Box::new(null(span)),
            },
            span,
        );
        let body = Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: vec![evaluate, wait].into(),
            },
            span,
        );
        let process = Statement::new(
            StatementKind::Forever {
                body: Box::new(body),
            },
            span,
        );
        let pid = self.next_pid;
        self.next_pid += 1;
        self.process_origin.insert(pid, (span, "PLA system task"));
        if !scope.is_empty() {
            self.process_scope_hint.insert(pid, scope);
        }
        self.event_queue
            .schedule(self.time, pid, ProcCont::from_vec(vec![process]));
    }
}

#[cfg(test)]
mod tests {
    use super::{LogicBit, Pla};

    fn bits(s: &str) -> Vec<LogicBit> {
        s.chars()
            .map(|c| match c {
                '0' => LogicBit::Zero,
                '1' => LogicBit::One,
                'x' => LogicBit::X,
                _ => LogicBit::Z,
            })
            .collect()
    }

    fn out(name: &str, word: &str, input: &str) -> LogicBit {
        let pla = Pla::parse(name).unwrap();
        pla.output(bits(word).into_iter().zip(bits(input)))
    }

    #[test]
    fn names() {
        assert!(Pla::parse("$async$nand$plane").is_some());
        for bad in ["$sync$and", "$sync$xor$array", "$sync$and$array$x", "$async"] {
            assert!(Pla::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn personality_formats() {
        use LogicBit::{One, X, Zero};
        // Array: 1 takes the input, 0 leaves it out.
        assert_eq!(out("$sync$and$array", "110", "110"), One);
        assert_eq!(out("$sync$and$array", "110", "101"), Zero);
        assert_eq!(out("$sync$or$array", "000", "111"), Zero);
        // Plane: 0 takes the complement, z leaves it out.
        assert_eq!(out("$sync$and$plane", "10?", "101"), One);
        assert_eq!(out("$sync$and$plane", "???", "xxx"), One);
        assert_eq!(out("$sync$nor$plane", "0??", "011"), Zero);
        // Unknown inputs and personality bits.
        assert_eq!(out("$sync$and$array", "11", "1x"), X);
        assert_eq!(out("$sync$nand$array", "11", "0z"), One);
        assert_eq!(out("$sync$or$plane", "x1", "00"), X);
        assert_eq!(out("$sync$or$plane", "x1", "01"), One);
    }
}
