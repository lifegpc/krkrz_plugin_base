## Benchmarks
### VecDeque vs Array
Tested with x86 msvc (Rust version: `1.98.0 (88d9e12ae 2026-08-18)`)
```
13:58:11 === VecDeque vs Array Benchmark ===
13:58:11 push_back / push             (N=100000) | VecDeque:   24.8323 ms | Array:   16.8399 ms | Array 1.47x faster
13:58:11 pop_back / pop               (N=100000) | VecDeque:   14.7403 ms | Array:   12.3052 ms | Array 1.20x faster
13:58:13 push_front / unshift         (N=30000 ) | VecDeque:    5.2769 ms | Array: 1547.3402 ms | VecDeque 293.23x faster
13:58:14 pop_front / shift            (N=30000 ) | VecDeque:    5.6066 ms | Array: 1487.7142 ms | VecDeque 265.35x faster
13:58:18 FIFO (push_back+pop_front)   (N=30000 ) | VecDeque:   10.7762 ms | Array: 3023.6175 ms | VecDeque 280.58x faster
13:58:18 read get(i) / a[i]           (N=100000) | VecDeque:   17.9366 ms | Array:    6.0062 ms | Array 2.99x faster
13:58:18 read v[i] / a[i]             (N=100000) | VecDeque:    5.1514 ms | Array:    6.3791 ms | VecDeque 1.24x faster
13:58:18 write set(i,v) / a[i]        (N=100000) | VecDeque:   20.9930 ms | Array:    7.5193 ms | Array 2.79x faster
13:58:18 write v[i] / a[i]            (N=100000) | VecDeque:    7.2252 ms | Array:    7.7346 ms | VecDeque 1.07x faster
13:58:18 peek front+back              (N=100000) | VecDeque:   29.6445 ms | Array:   20.1861 ms | Array 1.47x faster
13:58:18 contains / find (worst)      (N=200   ) | VecDeque:    1.6720 ms | Array:    1.3747 ms | Array 1.22x faster
13:58:18 find / find (worst)          (N=200   ) | VecDeque:    1.8642 ms | Array:    1.4963 ms | Array 1.25x faster
13:58:18 clear                        (N=100000) | VecDeque:    0.6475 ms | Array:    0.7852 ms | VecDeque 1.21x faster
13:58:18 === Done ===
```
