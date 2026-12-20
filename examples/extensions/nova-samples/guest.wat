(module
  ;; Nova extension guest ABI v1 sample.
  ;; Capabilities: ui only. No filesystem, network or process access is
  ;; requested, so the host enforces the sandbox and the extension remains
  ;; active in untrusted workspaces.
  (import "env" "nova_log" (func $log (param i32 i32 i32)))
  (memory (export "memory") 4)
  (global $bump (mut i32) (i32.const 1024))

  (func (export "nova_alloc") (param $len i32) (result i32)
    (local $ptr i32)
    (local.set $ptr (global.get $bump))
    (global.set $bump
      (i32.add (global.get $bump) (i32.add (local.get $len) (i32.const 8))))
    (local.get $ptr))

  (func $pack (param $ptr i32) (param $len i32) (result i64)
    (i64.or
      (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32))
      (i64.extend_i32_u (local.get $len))))

  ;; Command entry point: logs the JSON envelope and echoes it to the status bar.
  (func (export "nova_run") (param $ptr i32) (param $len i32) (result i64)
    (call $log (i32.const 1) (local.get $ptr) (local.get $len))
    (call $pack (local.get $ptr) (local.get $len)))

  ;; Formatter hook: identity formatter for the `sample` language.
  (func (export "nova_format") (param $ptr i32) (param $len i32) (result i64)
    (call $pack (local.get $ptr) (local.get $len)))

  ;; Linter hook: returns an empty JSON diagnostic array.
  (func (export "nova_lint") (param $ptr i32) (param $len i32) (result i64)
    (drop (local.get $ptr))
    (drop (local.get $len))
    (i32.store8 (i32.const 2048) (i32.const 91))
    (i32.store8 (i32.const 2049) (i32.const 93))
    (call $pack (i32.const 2048) (i32.const 2)))
)
