## Circular References

TJS2 uses reference counting without a cycle-collecting garbage collector.

### Direct Self-References (`VecDeque`)

`VecDeque` automatically compensates direct self-references when elements are added, overwritten, removed, or cleared by checking both `closure.Object` and `closure.ObjThis` against the owning instance:

- `a[0] = a;` (`Object == a`)
- `a[1] = function() {} incontextof a;` (`ObjThis == a`)

On destruction (`delete a;`), `Drop` balances and clears these references safely without re-entering destruction.

> Note: Upstream `krkrz`'s built-in `Array` only checks `ObjThis`, so `arr[0] = arr;` still leaks on stock `Array`.

### Indirect Cycles (`a <-> b`)

Direct self-reference compensation cannot detect multi-object reference cycles:

```tjs
var a = new VecDeque();
var b = new VecDeque();
a[0] = b;
b[0] = a; // indirect cycle: neither a nor b will be freed when deleted
```

To break or avoid indirect cycles:

1. Call `clear()` explicitly before deleting (e.g., `a.clear();` or `b.clear();`).
2. Use `weak()` to obtain a non-owning forwarding wrapper that does not call `AddRef` / `Release` on the target object:

```tjs
var a = new VecDeque();
var b = new VecDeque();
a[0] = b;
b[0] = a.weak(); // does not keep `a` alive
delete a;
delete b;
```

> **Safety Warning**: `weak()` stores a raw pointer to the target without tracking liveness. Ensure the target object remains alive while the wrapper is used; accessing a dangling weak wrapper is undefined behavior and will likely crash.

## Benchmarks
### VecDeque vs Array
Tested with x86 msvc (Rust version: `1.98.0 (88d9e12ae 2026-08-18)`)
```
13:58:11 === VecDeque vs Array Benchmark ===
09:41:12 push_back / push             (N=100000) | VecDeque:   21.3117 ms | Array:   18.5570 ms | Array 1.15x faster
09:41:12 pop_back / pop               (N=100000) | VecDeque:   15.6794 ms | Array:   16.3487 ms | VecDeque 1.04x faster
09:41:14 push_front / unshift         (N=30000 ) | VecDeque:    8.6317 ms | Array: 1746.1139 ms | VecDeque 202.29x faster
09:41:16 pop_front / shift            (N=30000 ) | VecDeque:    5.1274 ms | Array: 1536.1192 ms | VecDeque 299.59x faster
09:41:19 FIFO (push_back+pop_front)   (N=30000 ) | VecDeque:   10.8154 ms | Array: 2968.8148 ms | VecDeque 274.50x faster
09:41:19 read get(i) / a[i]           (N=100000) | VecDeque:   14.8350 ms | Array:    6.0120 ms | Array 2.47x faster
09:41:19 read v[i] / a[i]             (N=100000) | VecDeque:    4.7919 ms | Array:    6.1090 ms | VecDeque 1.27x faster
09:41:19 write set(i,v) / a[i]        (N=100000) | VecDeque:   19.6948 ms | Array:    7.3561 ms | Array 2.68x faster
09:41:19 write v[i] / a[i]            (N=100000) | VecDeque:    7.9224 ms | Array:    7.3837 ms | Array 1.07x faster
09:41:19 peek front+back              (N=100000) | VecDeque:   24.1827 ms | Array:   21.2448 ms | Array 1.14x faster
09:41:19 contains / find (worst)      (N=200   ) | VecDeque:    1.7536 ms | Array:    1.1701 ms | Array 1.50x faster
09:41:19 find / find (worst)          (N=200   ) | VecDeque:    1.7675 ms | Array:    1.1728 ms | Array 1.51x faster
09:41:19 clear                        (N=100000) | VecDeque:    0.9758 ms | Array:    0.7715 ms | Array 1.26x faster
13:58:18 === Done ===
```
