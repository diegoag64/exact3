use crate::support::*;

fn numeric(x: V) -> V {
    flr(x)
}
fn text_len(x: V) -> V {
    utf16(x)
}
fn collection(x: V) -> V {
    if truth(eq(len(x.clone()), n(0.0))) {
        a(vec![s("none")])
    } else {
        a(vec![s("some"), nth(x, n(0.0))])
    }
}
fn refusing(x: V) -> V {
    if truth(both(
        finite(x.clone()),
        both(eq(flr(x.clone()), x.clone()), le(n(0.0), x.clone())),
    )) {
        if truth(le(x.clone(), n(65536.0))) {
            seq(x)
        } else {
            a(vec![s("outside"), s("list-bound")])
        }
    } else {
        a(vec![s("error"), s("range-count")])
    }
}
fn formatting(ms: V, off: V, two: V) -> V {
    let wall = add(trunc(ms.clone()), mul(off.clone(), n(60000.0)));
    if truth(both(
        both(finite(ms), finite(off.clone())),
        both(
            le(n(-1080.0), off.clone()),
            both(
                le(off, n(1080.0)),
                both(
                    le(n(-62135596800000.0), wall.clone()),
                    le(wall.clone(), n(253402300799999.0)),
                ),
            ),
        ),
    )) {
        let leftover = rem(wall, n(86400000.0));
        let elapsed = if truth(lt(leftover.clone(), n(0.0))) {
            add(leftover, n(86400000.0))
        } else {
            leftover
        };
        let minutes = flr(div(elapsed, n(60000.0)));
        let hour = flr(div(minutes.clone(), n(60.0)));
        let h = if truth(eq(rem(hour.clone(), n(12.0)), n(0.0))) {
            n(12.0)
        } else {
            rem(hour.clone(), n(12.0))
        };
        let pad = if truth(both(two, lt(h.clone(), n(10.0)))) {
            s("0")
        } else {
            s("")
        };
        let m = rem(minutes, n(60.0));
        cat(
            cat(
                cat(
                    cat(cat(pad, decimal(h)), s(":")),
                    decimal(flr(div(m.clone(), n(10.0)))),
                ),
                decimal(rem(m, n(10.0))),
            ),
            if truth(lt(hour, n(12.0))) {
                s(" AM")
            } else {
                s(" PM")
            },
        )
    } else {
        s("")
    }
}
fn empty_router() -> V {
    a(vec![s(""), a(vec![]), n(0.0)])
}
fn selected_step(acc: V, pair: V) -> V {
    let tab = nth(pair.clone(), n(1.0));
    if truth(both(
        eq(nth(tab.clone(), n(0.0)), nth(acc.clone(), n(0.0))),
        lt(n(0.0), len(nth(tab, n(1.0)))),
    )) {
        put(acc, n(1.0), nth(pair, n(0.0)))
    } else {
        acc
    }
}
fn selected(r: V) -> V {
    nth(
        fold(
            indexed(nth(r.clone(), n(1.0))),
            a(vec![nth(r, n(0.0)), n(-1.0)]),
            selected_step,
        ),
        n(1.0),
    )
}
fn stack_at(r: V, i: V) -> V {
    nth(nth(nth(r, n(1.0)), i), n(1.0))
}
fn set_stack(r: V, i: V, stack: V) -> V {
    let tabs = nth(r.clone(), n(1.0));
    let tab = put(nth(tabs.clone(), i.clone()), n(1.0), stack);
    put(r, n(1.0), put(tabs, i, tab))
}
fn entry(id: V, d: V, tab: V) -> V {
    a(vec![
        id,
        nth(d.clone(), n(0.0)),
        nth(d.clone(), n(1.0)),
        tab,
        nth(d.clone(), n(3.0)),
        nth(d, n(4.0)),
    ])
}
fn can_mint(r: V) -> V {
    lt(nth(r, n(2.0)), n(9007199254740991.0))
}
fn seed_step(acc: V, root: V) -> V {
    let r = nth(acc.clone(), n(0.0));
    let d = if truth(eq(
        nth(root.clone(), n(0.0)),
        nth(nth(acc.clone(), n(1.0)), n(0.0)),
    )) {
        nth(acc.clone(), n(1.0))
    } else {
        root
    };
    if truth(both(nth(acc.clone(), n(2.0)), can_mint(r.clone()))) {
        let tab = a(vec![
            nth(d.clone(), n(2.0)),
            a(vec![entry(
                nth(r.clone(), n(2.0)),
                put(d.clone(), n(4.0), s("")),
                nth(d, n(2.0)),
            )]),
        ]);
        let next = put(
            put(r.clone(), n(1.0), append(nth(r.clone(), n(1.0)), tab)),
            n(2.0),
            add(nth(r, n(2.0)), n(1.0)),
        );
        a(vec![next, nth(acc, n(1.0)), b(true)])
    } else {
        put(acc, n(2.0), b(false))
    }
}
fn open_step(acc: V, pair: V) -> V {
    let d = nth(pair.clone(), n(1.0));
    let pos = nth(pair, n(0.0));
    let r = nth(acc.clone(), n(0.0));
    let old = nth(nth(acc.clone(), n(1.0)), pos.clone());
    let fragment = if truth(eq(add(pos, n(1.0)), nth(acc.clone(), n(3.0)))) {
        nth(d.clone(), n(4.0))
    } else {
        s("")
    };
    let keep = both(
        is_arr(old.clone()),
        eq(nth(old.clone(), n(2.0)), nth(d.clone(), n(1.0))),
    );
    if truth(both(
        nth(acc.clone(), n(4.0)),
        either(keep.clone(), can_mint(r.clone())),
    )) {
        let id = if truth(keep.clone()) {
            nth(old.clone(), n(0.0))
        } else {
            nth(r.clone(), n(2.0))
        };
        let fragment = if truth(both(
            keep.clone(),
            ne(
                add(len(nth(acc.clone(), n(2.0))), n(1.0)),
                nth(acc.clone(), n(3.0)),
            ),
        )) {
            nth(old, n(5.0))
        } else {
            fragment
        };
        let e = entry(id, put(d.clone(), n(4.0), fragment), nth(d, n(2.0)));
        let r = if truth(keep) {
            r.clone()
        } else {
            put(r.clone(), n(2.0), add(nth(r, n(2.0)), n(1.0)))
        };
        a(vec![
            r,
            nth(acc.clone(), n(1.0)),
            append(nth(acc.clone(), n(2.0)), e),
            nth(acc, n(3.0)),
            b(true),
        ])
    } else {
        put(acc, n(4.0), b(false))
    }
}
fn do_open(r: V, chain: V, roots: V) -> V {
    if truth(eq(len(chain.clone()), n(0.0))) {
        r.clone()
    } else {
        let d = nth(chain.clone(), n(0.0));
        let seeded = if truth(eq(len(nth(r.clone(), n(1.0))), n(0.0))) {
            fold(roots, a(vec![r.clone(), d.clone(), b(true)]), seed_step)
        } else {
            a(vec![r.clone(), d.clone(), b(true)])
        };
        let out = put(nth(seeded.clone(), n(0.0)), n(0.0), nth(d, n(2.0)));
        let i = selected(out.clone());
        if truth(either(lt(i.clone(), n(0.0)), neg(nth(seeded, n(2.0))))) {
            r.clone()
        } else {
            let result = fold(
                indexed(chain.clone()),
                a(vec![
                    out.clone(),
                    stack_at(out, i.clone()),
                    a(vec![]),
                    len(chain),
                    b(true),
                ]),
                open_step,
            );
            if truth(nth(result.clone(), n(4.0))) {
                set_stack(nth(result.clone(), n(0.0)), i, nth(result, n(2.0)))
            } else {
                r.clone()
            }
        }
    }
}
fn do_back(r: V) -> V {
    let i = selected(r.clone());
    if truth(lt(i.clone(), n(0.0))) {
        r.clone()
    } else {
        let stack = stack_at(r.clone(), i.clone());
        if truth(lt(n(1.0), len(stack.clone()))) {
            set_stack(r, i, take(stack.clone(), sub(len(stack), n(1.0))))
        } else {
            r.clone()
        }
    }
}
fn do_select(r: V, name: V) -> V {
    let target = put(r.clone(), n(0.0), name.clone());
    let i = selected(target.clone());
    if truth(lt(i.clone(), n(0.0))) {
        r.clone()
    } else {
        if truth(eq(nth(r.clone(), n(0.0)), name)) {
            set_stack(target, i.clone(), take(stack_at(r, i), n(1.0)))
        } else {
            target
        }
    }
}
fn do_push(r: V, d: V, chain: V, roots: V) -> V {
    if truth(eq(len(nth(r.clone(), n(1.0))), n(0.0))) {
        do_open(r, chain, roots)
    } else {
        let i = selected(r.clone());
        if truth(either(lt(i.clone(), n(0.0)), neg(is_arr(d.clone())))) {
            r.clone()
        } else {
            let stack = stack_at(r.clone(), i.clone());
            let top = nth(stack.clone(), sub(len(stack.clone()), n(1.0)));
            if truth(eq(nth(top.clone(), n(2.0)), nth(d.clone(), n(1.0)))) {
                set_stack(
                    r,
                    i,
                    append(
                        take(stack.clone(), sub(len(stack), n(1.0))),
                        put(top, n(5.0), nth(d, n(4.0))),
                    ),
                )
            } else {
                if truth(can_mint(r.clone())) {
                    let e = entry(nth(r.clone(), n(2.0)), d, nth(r.clone(), n(0.0)));
                    set_stack(
                        put(r.clone(), n(2.0), add(nth(r, n(2.0)), n(1.0))),
                        i,
                        append(stack, e),
                    )
                } else {
                    r.clone()
                }
            }
        }
    }
}
fn do_replace(r: V, d: V, chain: V, roots: V) -> V {
    if truth(eq(len(nth(r.clone(), n(1.0))), n(0.0))) {
        do_open(r, chain, roots)
    } else {
        let i = selected(r.clone());
        if truth(either(lt(i.clone(), n(0.0)), neg(is_arr(d.clone())))) {
            r.clone()
        } else {
            let stack = stack_at(r.clone(), i.clone());
            if truth(both(
                eq(len(stack.clone()), n(1.0)),
                ne(
                    nth(d.clone(), n(0.0)),
                    nth(nth(nth(r.clone(), n(1.0)), i.clone()), n(0.0)),
                ),
            )) {
                r.clone()
            } else {
                let old = nth(stack.clone(), sub(len(stack.clone()), n(1.0)));
                set_stack(
                    r.clone(),
                    i,
                    append(
                        take(stack.clone(), sub(len(stack), n(1.0))),
                        entry(nth(old, n(0.0)), d, nth(r, n(0.0))),
                    ),
                )
            }
        }
    }
}
fn find_visit(acc: V, pair: V) -> V {
    if truth(eq(
        nth(nth(pair.clone(), n(1.0)), n(2.0)),
        nth(acc.clone(), n(0.0)),
    )) {
        put(acc, n(1.0), nth(pair, n(0.0)))
    } else {
        acc
    }
}
fn find_tab(acc: V, pair: V) -> V {
    let tab = nth(pair.clone(), n(1.0));
    let stack = nth(tab.clone(), n(1.0));
    let top = nth(stack.clone(), sub(len(stack), n(1.0)));
    if truth(both(
        eq(nth(acc.clone(), n(2.0)), n(-1.0)),
        both(
            ne(nth(tab, n(0.0)), nth(acc.clone(), n(1.0))),
            eq(nth(top, n(2.0)), nth(acc.clone(), n(0.0))),
        ),
    )) {
        put(acc, n(2.0), nth(pair, n(0.0)))
    } else {
        acc
    }
}
fn arrive_stack(stack: V, fragment: V, write: V) -> V {
    if truth(write) {
        append(
            take(stack.clone(), sub(len(stack.clone()), n(1.0))),
            put(
                nth(stack.clone(), sub(len(stack), n(1.0))),
                n(5.0),
                fragment,
            ),
        )
    } else {
        stack
    }
}
fn do_go(r: V, d: V, chain: V, roots: V) -> V {
    if truth(neg(is_arr(d.clone()))) {
        r.clone()
    } else {
        let i = selected(r.clone());
        let stack = if truth(lt(i.clone(), n(0.0))) {
            a(vec![])
        } else {
            stack_at(r.clone(), i.clone())
        };
        let pos = nth(
            fold(
                indexed(stack.clone()),
                a(vec![nth(d.clone(), n(1.0)), n(-1.0)]),
                find_visit,
            ),
            n(1.0),
        );
        if truth(le(n(0.0), pos.clone())) {
            let write = either(
                eq(add(pos.clone(), n(1.0)), len(stack.clone())),
                ne(nth(d.clone(), n(4.0)), s("")),
            );
            set_stack(
                r,
                i,
                arrive_stack(take(stack, add(pos, n(1.0))), nth(d, n(4.0)), write),
            )
        } else {
            let j = nth(
                fold(
                    indexed(nth(r.clone(), n(1.0))),
                    a(vec![
                        nth(d.clone(), n(1.0)),
                        nth(r.clone(), n(0.0)),
                        n(-1.0),
                    ]),
                    find_tab,
                ),
                n(2.0),
            );
            if truth(le(n(0.0), j.clone())) {
                let out = set_stack(
                    r.clone(),
                    j.clone(),
                    arrive_stack(
                        stack_at(r.clone(), j.clone()),
                        nth(d.clone(), n(4.0)),
                        ne(nth(d, n(4.0)), s("")),
                    ),
                );
                do_select(out, nth(nth(nth(r, n(1.0)), j), n(0.0)))
            } else {
                do_push(r, d, chain, roots)
            }
        }
    }
}
fn router(r: V, verb: V, d: V, chain: V, roots: V) -> V {
    if truth(eq(verb.clone(), s("open"))) {
        do_open(r, chain, roots)
    } else {
        if truth(eq(verb.clone(), s("push"))) {
            do_push(r, d, chain, roots)
        } else {
            if truth(eq(verb.clone(), s("replace"))) {
                do_replace(r, d, chain, roots)
            } else {
                if truth(eq(verb.clone(), s("back"))) {
                    do_back(r)
                } else {
                    if truth(eq(verb, s("select"))) {
                        do_select(r, d)
                    } else {
                        do_go(r, d, chain, roots)
                    }
                }
            }
        }
    }
}
fn empty_resource() -> V {
    a(vec![n(0.0), nil(), b(false)])
}
fn resource(r: V, gate: V, args: V, force: V, answer: V) -> V {
    if truth(gate) {
        if truth(both(neg(force), eq(nth(r.clone(), n(1.0)), args.clone()))) {
            r.clone()
        } else {
            a(vec![answer, args, b(false)])
        }
    } else {
        a(vec![nth(r, n(0.0)), nil(), b(true)])
    }
}
