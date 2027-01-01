# Independent shipping-rule consumer

The sample is a standalone Cargo application with its own lockfile. It depends on a local, extracted `spoolstep-0.3.0.crate`, through the declared sibling `candidate/` directory. It uses the public compiler, typed session, instruction observer and portable recipe API only. The staging command creates an independent directory outside the source checkout.

## Units and inputs

The synthetic order has three named integer fields. `subtotal_cents` and `shipping_cents` are nonnegative signed 64-bit cents. `member_flag` is 0 or 1. The host validates these fields and maps them into the fixed recorded tape in that order. VM semantics and compiler version are `spoolstep-vm-1` and `spoolstep-compiler-1`.

For a subtotal of at least 10,000 cents the shipping discount is half the shipping fee. A member with a subtotal of at least 5,000 cents receives one quarter of the shipping fee if the first tier does not apply. Division floors nonnegative cents. The rule emits the discount in cents and returns subtotal plus the discounted shipping charge. All addition is checked. For a valid input whose total exceeds signed i64, the VM traps and the host oracle independently identifies overflow using i128. Rejected fields never enter the VM. Database, network, currency conversion and other side effects belong to the host application.

The separate host oracle checks nine valid cases (including zero, equality, rounding and overflow) and three rejected inputs. For the faulty rule at `[10000,901,0]`, the host expects discount `450`, total `10451`, and qualification `1`. At the faulty threshold the local `qualifies` is `0`, the eventual discount is `0`, and total `10901`. The first wrong decision store completes at step 10, source line 6, bytecode PC 9. The exported recipe stops immediately after that store, before discount initialization at line 7. The stored value and last-store coordinates identify the failing operation.

## Reproduce from a local package

From the repository root:

```sh
cargo package --locked --offline --allow-dirty --no-verify
work=$(bash consumer/stage.sh target/package/spoolstep-0.3.0.crate)
cargo run --locked --offline --manifest-path "$work/Cargo.toml" -- --export "$work/decision.json"
cargo build --release --locked
target/release/spoolstep validate "$work/decision.json"
```

The consumer succeeds when all corrected cases match the independent oracle, rejected inputs are rejected and the deliberately faulty rule diverges at the expected decision. Export is explicit and the file is created without overwriting an existing file.

Open the downloaded recipe in the browser debugger using the local file control. The status should say `verified_match`, the step is 10, the local `qualifies` is 0 and the inspector indicates the last store on line 6. Move backward one instruction, check the preceding arithmetic, and step forward to reproduce the store. Alternatively use VS Code's **Spoolstep: Open Verified Replay** and evaluate the read-only expression `qualifies` in the current frame. Compare the typed last-store coordinates using **Spoolstep: Inspect VM Position**.

The standalone application is an authored synthetic integration sample. General Rust debugging and real external consumer adoption remain outside its scope.
