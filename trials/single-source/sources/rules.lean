def numeric (x : V) : V :=
  (flr x)

def text_len (x : V) : V :=
  (utf16 x)

def collection (x : V) : V :=
  (if truth (eq (len x) (n (0))) then (a [(s "none")]) else (a [(s "some"), (nth x (n (0)))]))

def refusing (x : V) : V :=
  (if truth (both (finite x) (both (eq (flr x) x) (le (n (0)) x)))
    then (if truth (le x (n (65536))) then (seq x) else (a [(s "outside"), (s "list-bound")]))
    else (a [(s "error"), (s "range-count")]))

def formatting (ms : V) (off : V) (two : V) : V :=
  (let wall := (add (trunc ms) (mul off (n (60000))));
    (if truth (both
                (both (finite ms) (finite off))
                (both
                  (le (n (-1080)) off)
                  (both
                    (le off (n (1080)))
                    (both (le (n (-62135596800000)) wall) (le wall (n (253402300799999)))))))
      then (let leftover := (rem wall (n (86400000)));
             (let elapsed := (if truth (lt leftover (n (0)))
                               then (add leftover (n (86400000)))
                               else leftover);
               (let minutes := (flr (div elapsed (n (60000))));
                 (let hour := (flr (div minutes (n (60))));
                   (let h := (if truth (eq (rem hour (n (12))) (n (0)))
                               then (n (12))
                               else (rem hour (n (12))));
                     (let pad := (if truth (both two (lt h (n (10)))) then (s "0") else (s ""));
                       (let m := (rem minutes (n (60)));
                         (cat
                           (cat
                             (cat
                               (cat (cat pad (decimal h)) (s ":"))
                               (decimal (flr (div m (n (10))))))
                             (decimal (rem m (n (10)))))
                           (if truth (lt hour (n (12))) then (s " AM") else (s " PM"))))))))))
      else (s "")))

def empty_router  : V :=
  (a [(s ""), (a []), (n (0))])

def selected_step (acc : V) (pair : V) : V :=
  (let tab := (nth pair (n (1)));
    (if truth (both (eq (nth tab (n (0))) (nth acc (n (0)))) (lt (n (0)) (len (nth tab (n (1))))))
      then (put acc (n (1)) (nth pair (n (0))))
      else acc))

def selected (r : V) : V :=
  (nth (fold (indexed (nth r (n (1)))) (a [(nth r (n (0))), (n (-1))]) selected_step) (n (1)))

def stack_at (r : V) (i : V) : V :=
  (nth (nth (nth r (n (1))) i) (n (1)))

def set_stack (r : V) (i : V) (stack : V) : V :=
  (let tabs := (nth r (n (1)));
    (let tab := (put (nth tabs i) (n (1)) stack); (put r (n (1)) (put tabs i tab))))

def entry (id : V) (d : V) (tab : V) : V :=
  (a [id, (nth d (n (0))), (nth d (n (1))), tab, (nth d (n (3))), (nth d (n (4)))])

def can_mint (r : V) : V :=
  (lt (nth r (n (2))) (n (9007199254740991)))

def seed_step (acc : V) (root : V) : V :=
  (let r := (nth acc (n (0)));
    (let d := (if truth (eq (nth root (n (0))) (nth (nth acc (n (1))) (n (0))))
                then (nth acc (n (1)))
                else root);
      (if truth (both (nth acc (n (2))) (can_mint r))
        then (let tab := (a [
                           (nth d (n (2))),
                           (a [(entry (nth r (n (2))) (put d (n (4)) (s "")) (nth d (n (2))))])]);
               (let next := (put
                              (put r (n (1)) (append (nth r (n (1))) tab))
                              (n (2))
                              (add (nth r (n (2))) (n (1))));
                 (a [next, (nth acc (n (1))), (b true)])))
        else (put acc (n (2)) (b false)))))

def open_step (acc : V) (pair : V) : V :=
  (let d := (nth pair (n (1)));
    (let pos := (nth pair (n (0)));
      (let r := (nth acc (n (0)));
        (let old := (nth (nth acc (n (1))) pos);
          (let fragment := (if truth (eq (add pos (n (1))) (nth acc (n (3))))
                             then (nth d (n (4)))
                             else (s ""));
            (let keep := (both (is_arr old) (eq (nth old (n (2))) (nth d (n (1)))));
              (if truth (both (nth acc (n (4))) (either keep (can_mint r)))
                then (let id := (if truth keep then (nth old (n (0))) else (nth r (n (2))));
                       (let fragment := (if truth (both
                                                    keep
                                                    (ne
                                                      (add (len (nth acc (n (2)))) (n (1)))
                                                      (nth acc (n (3)))))
                                          then (nth old (n (5)))
                                          else fragment);
                         (let e := (entry id (put d (n (4)) fragment) (nth d (n (2))));
                           (let r := (if truth keep
                                       then r
                                       else (put r (n (2)) (add (nth r (n (2))) (n (1)))));
                             (a [
                               r,
                               (nth acc (n (1))),
                               (append (nth acc (n (2))) e),
                               (nth acc (n (3))),
                               (b true)])))))
                else (put acc (n (4)) (b false)))))))))

def do_open (r : V) (chain : V) (roots : V) : V :=
  (if truth (eq (len chain) (n (0)))
    then r
    else (let d := (nth chain (n (0)));
           (let seeded := (if truth (eq (len (nth r (n (1)))) (n (0)))
                            then (fold roots (a [r, d, (b true)]) seed_step)
                            else (a [r, d, (b true)]));
             (let out := (put (nth seeded (n (0))) (n (0)) (nth d (n (2))));
               (let i := (selected out);
                 (if truth (either (lt i (n (0))) (neg (nth seeded (n (2)))))
                   then r
                   else (let result := (fold
                                         (indexed chain)
                                         (a [out, (stack_at out i), (a []), (len chain), (b true)])
                                         open_step);
                          (if truth (nth result (n (4)))
                            then (set_stack (nth result (n (0))) i (nth result (n (2))))
                            else r))))))))

def do_back (r : V) : V :=
  (let i := (selected r);
    (if truth (lt i (n (0)))
      then r
      else (let stack := (stack_at r i);
             (if truth (lt (n (1)) (len stack))
               then (set_stack r i (take stack (sub (len stack) (n (1)))))
               else r))))

def do_select (r : V) (name : V) : V :=
  (let target := (put r (n (0)) name);
    (let i := (selected target);
      (if truth (lt i (n (0)))
        then r
        else (if truth (eq (nth r (n (0))) name)
               then (set_stack target i (take (stack_at r i) (n (1))))
               else target))))

def do_push (r : V) (d : V) (chain : V) (roots : V) : V :=
  (if truth (eq (len (nth r (n (1)))) (n (0)))
    then (do_open r chain roots)
    else (let i := (selected r);
           (if truth (either (lt i (n (0))) (neg (is_arr d)))
             then r
             else (let stack := (stack_at r i);
                    (let top := (nth stack (sub (len stack) (n (1))));
                      (if truth (eq (nth top (n (2))) (nth d (n (1))))
                        then (set_stack
                               r
                               i
                               (append
                                 (take stack (sub (len stack) (n (1))))
                                 (put top (n (5)) (nth d (n (4))))))
                        else (if truth (can_mint r)
                               then (let e := (entry (nth r (n (2))) d (nth r (n (0))));
                                      (set_stack
                                        (put r (n (2)) (add (nth r (n (2))) (n (1))))
                                        i
                                        (append stack e)))
                               else r)))))))

def do_replace (r : V) (d : V) (chain : V) (roots : V) : V :=
  (if truth (eq (len (nth r (n (1)))) (n (0)))
    then (do_open r chain roots)
    else (let i := (selected r);
           (if truth (either (lt i (n (0))) (neg (is_arr d)))
             then r
             else (let stack := (stack_at r i);
                    (if truth (both
                                (eq (len stack) (n (1)))
                                (ne (nth d (n (0))) (nth (nth (nth r (n (1))) i) (n (0)))))
                      then r
                      else (let old := (nth stack (sub (len stack) (n (1))));
                             (set_stack
                               r
                               i
                               (append
                                 (take stack (sub (len stack) (n (1))))
                                 (entry (nth old (n (0))) d (nth r (n (0))))))))))))

def find_visit (acc : V) (pair : V) : V :=
  (if truth (eq (nth (nth pair (n (1))) (n (2))) (nth acc (n (0))))
    then (put acc (n (1)) (nth pair (n (0))))
    else acc)

def find_tab (acc : V) (pair : V) : V :=
  (let tab := (nth pair (n (1)));
    (let stack := (nth tab (n (1)));
      (let top := (nth stack (sub (len stack) (n (1))));
        (if truth (both
                    (eq (nth acc (n (2))) (n (-1)))
                    (both
                      (ne (nth tab (n (0))) (nth acc (n (1))))
                      (eq (nth top (n (2))) (nth acc (n (0))))))
          then (put acc (n (2)) (nth pair (n (0))))
          else acc))))

def arrive_stack (stack : V) (fragment : V) (write : V) : V :=
  (if truth write
    then (append
           (take stack (sub (len stack) (n (1))))
           (put (nth stack (sub (len stack) (n (1)))) (n (5)) fragment))
    else stack)

def do_go (r : V) (d : V) (chain : V) (roots : V) : V :=
  (if truth (neg (is_arr d))
    then r
    else (let i := (selected r);
           (let stack := (if truth (lt i (n (0))) then (a []) else (stack_at r i));
             (let pos := (nth
                           (fold (indexed stack) (a [(nth d (n (1))), (n (-1))]) find_visit)
                           (n (1)));
               (if truth (le (n (0)) pos)
                 then (let write := (either
                                      (eq (add pos (n (1))) (len stack))
                                      (ne (nth d (n (4))) (s "")));
                        (set_stack
                          r
                          i
                          (arrive_stack (take stack (add pos (n (1)))) (nth d (n (4))) write)))
                 else (let j := (nth
                                  (fold
                                    (indexed (nth r (n (1))))
                                    (a [(nth d (n (1))), (nth r (n (0))), (n (-1))])
                                    find_tab)
                                  (n (2)));
                        (if truth (le (n (0)) j)
                          then (let out := (set_stack
                                             r
                                             j
                                             (arrive_stack
                                               (stack_at r j)
                                               (nth d (n (4)))
                                               (ne (nth d (n (4))) (s ""))));
                                 (do_select out (nth (nth (nth r (n (1))) j) (n (0)))))
                          else (do_push r d chain roots))))))))

def router (r : V) (verb : V) (d : V) (chain : V) (roots : V) : V :=
  (if truth (eq verb (s "open"))
    then (do_open r chain roots)
    else (if truth (eq verb (s "push"))
           then (do_push r d chain roots)
           else (if truth (eq verb (s "replace"))
                  then (do_replace r d chain roots)
                  else (if truth (eq verb (s "back"))
                         then (do_back r)
                         else (if truth (eq verb (s "select"))
                                then (do_select r d)
                                else (do_go r d chain roots))))))

def empty_resource  : V :=
  (a [(n (0)), (nil), (b false)])

def resource (r : V) (gate : V) (args : V) (force : V) (answer : V) : V :=
  (if truth gate
    then (if truth (both (neg force) (eq (nth r (n (1))) args))
           then r
           else (a [answer, args, (b false)]))
    else (a [(nth r (n (0))), (nil), (b true)]))
