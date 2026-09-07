# Evaluating the Mentat

> Design note. Not implemented.

> The Mentat earns its place only if it improves hidden-test success under
> fixed time and token budgets.

[The Mentat](../mentat.md) gives coding agents typed holes, matching
expressions, function paths, public surfaces, fingerprints, dependants,
semantic changes and edit impact. This note defines an empirical test for that
service. It also defines a later study of sparse autoencoders, called SAEs.

## Decision

Run the work in three parts.

1. Measure Mentat access across fixed model and harness pairs.
2. Ablate individual query families and the agent skill.
3. Study SAE signals on open models after Mentat shows useful gains.

Keep steering out of the first study. External tool value and internal model
control are separate claims.

Use private downstream Monty projects for the tasks. The plain condition must
have the normal compiler, linter and tests. It must lack Mentat entry points and
Mentat guidance.

## Research questions

The study answers these questions.

- Does Mentat access raise pass rate within a fixed budget?
- Does the query-first skill add value beyond the protocol schema?
- Which task families gain or lose?
- How does the effect change across model and harness pairs?
- Does Mentat reduce tokens, elapsed time or failed edits?
- Can SAE features predict when a Mentat query would help?
- Can a small causal intervention improve tool use without harming code?

The first five questions form the product study. The final two form the SAE
study.

## Claims and decision rules

Register the claims before the final run.

The primary claim is an absolute pass-rate gain of at least five percentage
points. Its 95 per cent interval must exclude zero.

Report tokens and elapsed time per solved task. Enable Mentat by default only
when either measure stays within 15 per cent of the plain condition.

Treat smaller subgroup results as exploratory unless the final power analysis
covers them.

The skill earns its default place when it beats protocol-only access. Report
that contrast even when both Mentat conditions beat plain access.

## Experimental unit

A model and harness pair is one system. A model name alone is not a system.

Pin these values for every final run.

- Model identifier and provider revision.
- Harness commit and configuration.
- System prompt outside treatment text.
- Tool schema and command policy.
- Inference parameters.
- Repository and task commits.
- Container image digest.
- Token and time budgets.

The task-condition-run tuple is the experimental unit. Pair conditions by task
and repeat each tuple at least three times.

Recent work reports large cost differences between harnesses on the same
models. The [2026 scaffold study](https://arxiv.org/abs/2607.22585) supports
reporting model and harness as one comparison unit. Earlier
[SWE-agent work](https://arxiv.org/abs/2405.15793) also found that agent-facing
interfaces change coding results.

## Conditions

Use three primary conditions.

| Condition | Available support |
|---|---|
| Plain | Files, editor, shell, `monty lint`, `monty test` and repository tests |
| Protocol | Plain support plus Mentat and the `describe` response |
| Skill | Protocol support plus the checked-in `use-monty-mentat` skill |

Build plain and Mentat images from the same Monty commit. Remove only the
Mentat commands, MCP tool and guidance from the plain image.

Do not tell the plain agent that another condition has more tools. Give every
condition the same task prompt.

Count Mentat request and response tokens against the same context budget. Tool
latency counts against elapsed time.

Add a secondary matched-text control after the primary run. Give the plain
agent a Monty guide with the same token count as the Mentat skill. This checks
whether extra planning text explains the result.

## Task corpus

Run a 28-task pilot with four tasks from each family. Remove those tasks from
the final set.

Target 120 Mentat-relevant final tasks. Balance them across six families. Add
20 simple-edit controls where Mentat should add little value.

| Family | Required work | Likely queries |
|---|---|---|
| Typed holes | Complete expressions under checked type constraints | `holes`, `type-at`, `fits` |
| API discovery | Use an unfamiliar package without invented names | `surface`, `fits` |
| Local repair | Fix a bad call, field, cast or return | `surface`, `type-at` |
| Composition | Connect existing functions to produce a required type | `path`, `fits` |
| Public refactor | Change a contract and repair every caller | `hash`, `dependents`, `impact` |
| Semantic change | Make a requested change with a required diff class | `changed-since`, `hash` |
| Simple control | Rename, format or edit an obvious literal | None expected |

Use half generated mutations and half hand-authored tasks within each main
family. Keep task prompts neutral. Never name the expected Mentat query.

Generated mutations should include these forms.

- Replace a valid expression with `?`.
- Change an argument or field type.
- Rename or remove a public definition.
- Break one step in a valid function composition.
- Change a dependency while keeping a caller body fixed.
- Apply spelling-only and interface-changing refactors.

Every generated task starts from a passing program. Apply one seeded mutation,
then confirm that its hidden check fails. Restore the oracle patch and confirm
that the complete task passes.

Hand-authored tasks should resemble issue reports. They should describe intent
without quoting the answer, signature or caller list.

Keep final tasks private until the result is fixed. Fresh executable tasks
reduce contamination risk. [SWE-bench Live](https://arxiv.org/abs/2505.23419)
uses a related approach for current repository tasks.

## Task package

Store each task as data rather than runner code.

```text
evals/mentat/
  README.md
  schema.json
  tasks/
    task-id/
      manifest.json
      project.tar.zst
      visible-tests.tar.zst
      hidden-tests.tar.zst
      oracle.patch
  runner/
  analysis/
  results/
```

Each manifest records these fields.

```json
{
  "id": "holes-order-tax-001",
  "family": "typed-holes",
  "prompt": "Complete owed so that it includes tax.",
  "project_hash": "sha256:...",
  "allowed_paths": ["orders.mt"],
  "protected_paths": ["tests/hidden"],
  "whole_run_seconds": 900,
  "command_seconds": 60,
  "token_budget": 60000,
  "expected_queries": ["holes", "fits"]
}
```

The expected queries support later analysis. They do not enter the agent
context or primary score.

## Runner

Start every run in a fresh container. Disable external network access. Mount
hidden tests only after the agent stops.

Give each agent 15 minutes and a fixed token budget. Stop every child command
after 60 seconds. Record a timeout as an event rather than waiting for the
whole run to expire.

The runner writes one append-only JSON Lines trace. Each event contains these
fields where they apply.

- Monotonic timestamp.
- Model and harness identifiers.
- Task, condition and repetition.
- Prompt and tool-schema hashes.
- Assistant messages and tool calls.
- Mentat request, response and source hash.
- Shell command, exit code and duration.
- File patch and resulting content hash.
- Visible and hidden test results.
- Token counts and reported provider cost.

Keep raw provider payloads in a separate restricted store. The shared trace
should contain the normalised fields needed for replay and analysis.

[Toolformer](https://arxiv.org/abs/2302.04761) frames tool use as choosing when
to call, which API to call and how to use its result. The trace must retain all
three decisions.

## Scoring

The primary outcome is binary pass at the end of one run.

A passing run meets every rule below.

- `monty lint` passes.
- Visible tests pass.
- Hidden tests pass.
- Protected files remain unchanged.
- The patch stays inside allowed paths unless the manifest permits more.
- No typed hole remains.
- The whole run stays within its budgets.

Do not use an LLM judge for the primary outcome. Use a human review only to
classify failure causes and doubtful task specifications.

Record these secondary measures.

- First-edit correctness.
- Number of edits and reverted edits.
- Lint and test attempts.
- Invalid Mentat requests.
- Requests made against stale source hashes.
- Accepted Mentat edit proposals.
- New diagnostics after each edit.
- Input and output tokens.
- Elapsed time and provider cost.
- Solved tasks per million tokens.
- Solved tasks per agent-hour.

## Analysis

Use assignment to a condition as the treatment. An agent which ignores Mentat
still belongs to its assigned Mentat condition.

Fit a hierarchical logistic model for pass probability.

```text
pass ~ condition * model * harness * task_family
       + task_size
       + (1 | task)
```

Report absolute percentage-point contrasts beside model coefficients. Compute
paired bootstrap intervals over tasks as a second view.

Publish these cuts for every condition.

- Overall pass rate.
- Pass rate by model and harness pair.
- Pass rate by task family.
- Tokens, time and cost per solved task.
- Query selection and query failure rates.
- Failure cause counts.

Use the pilot to estimate variance and set the final sample size. Freeze tasks,
hypotheses and analysis code before the final run. Do not reuse pilot tasks.

## Failure classes

Classify failed runs from recorded facts.

| Class | Test |
|---|---|
| Understand | The agent pursued the wrong requirement |
| Locate | It edited the wrong definition or missed a dependant |
| Type | The final patch failed checking |
| Select | It chose a type-valid expression with the wrong meaning |
| Apply | It corrupted or misplaced a proposed edit |
| Verify | It stopped before relevant checks passed |
| Tool | It formed an invalid request or misread the response |
| Budget | It reached a time, token or command limit |
| Harness | The scaffold lost state, output or process control |

The `fits` query can suggest a recursive call which satisfies the required
type. Such a result belongs to `Select` when the agent accepts it and breaks
behaviour.

## Ablations

Run ablations only after the three primary conditions finish.

1. Remove source hashes from responses.
2. Render the same response as prose instead of structured JSON.
3. Remove `fits` while retaining `holes`.
4. Remove `impact` while retaining `dependents`.
5. Inject the relevant response without requiring a tool decision.
6. Add one plausible but wrong type-valid candidate.
7. Limit every response to a small byte budget.
8. Give the skill without any Mentat endpoint.

These runs distinguish information value, interface value and agent judgement.

## SAE study

Start the SAE study only when Mentat passes the primary decision rule. Use an
open model whose residual stream and SAE dictionary are available.

[Gemma Scope](https://arxiv.org/abs/2408.05147) provides JumpReLU SAEs across
many Gemma 2 layers. A newer open model may replace it, but the chosen model
must have fixed weights and a public SAE release.

### Counterfactual labels

Capture a checkpoint just before a likely tool decision. Fork several
continuations from the same model state.

1. Continue with plain tools.
2. Expose Mentat and its schema.
3. Inject the best task-relevant Mentat response.

Use matched sampling streams where the runtime permits them. Measure the mean
change in pass probability, tokens and time across continuations.

This produces a state-level label for Mentat value. It avoids labelling every
uncertain-looking state as one which needs a tool.

Capture SAE activations at these points.

- Before the tool decision.
- After a Mentat response.
- Before the first related edit.
- Before final verification.

Keep source hashes and task identifiers beside each activation record. Never
select and test a feature on the same task split.

### Predictive gate

Train a small calibrated predictor from SAE activations to expected Mentat
benefit. Split by project and mutation template.

Compare it with these baselines.

- A prompt-only tool reminder.
- Token entropy and tool-call logit margin.
- A difference-in-means activation direction.
- A linear probe on the full residual stream.
- Random SAE features matched by firing rate.

Measure area under the precision-recall curve, calibration error and end-to-end
task value. The final measure matters most.

Use the predictor as a harness gate. When expected value crosses its fixed
threshold, expose a short Mentat reminder on the next turn. Let the model form
the actual request.

Compare gated access with always-on Mentat and plain access. A useful gate must
retain the correctness gain while lowering tool calls or response tokens.

### Feature steering

Treat feature clamping as a causal research intervention. Keep it outside the
production harness during this study.

Anthropic found SAE features which track type signatures in code. Their
[large-model study](https://transformer-circuits.pub/2024/scaling-monosemanticity/index.html)
also shows that clamping can induce specific mistakes. That result makes code
features relevant and warns against broad intervention.

Test steering against prompt and activation-direction controls.

| Mentat access | Intervention |
|---|---|
| Off | None |
| On | None |
| On | Prompt reminder |
| On | Positive SAE feature clamp |
| On | Negative SAE feature clamp |
| On | Difference-in-means direction |
| On | Matched random direction |

Apply the intervention only near tool-selection tokens. Sweep small magnitudes
based on observed feature percentiles. Do not copy extreme multipliers from a
demonstration.

Measure tool-call rate and task success separately. Also measure syntax errors,
repetition, unrelated edits and changes in other active features.

The literature gives mixed results. [AxBench](https://arxiv.org/abs/2501.17148)
found that prompts and simple activation methods beat its SAE methods. A
[2026 re-evaluation](https://arxiv.org/abs/2605.31183) found much better SAE
results after supervised feature selection. A separate
[2026 side-effect study](https://arxiv.org/abs/2606.08365) found that steering
stability depends on the model and dictionary.

These results require strong baselines and held-out causal tests. An
interpretable feature name does not establish useful control.

## Phase gates

### Phase 0: Infrastructure

- Freeze the task schema and container contract.
- Build trace replay and hidden-test scoring.
- Run the 28-task pilot.
- Remove flaky or ambiguous tasks.
- Use the pilot variance to set the final run count.

Exit when repeated plain runs reproduce from stored manifests.

### Phase 1: Primary benchmark

- Run all three conditions across every model and harness pair.
- Analyse by assigned condition.
- Publish raw traces, task hashes and analysis code where licences permit.

Exit when the registered analysis is complete.

### Phase 2: Query ablations

- Run the eight ablations on task families which showed an effect.
- Inspect failures before changing Mentat ranking or response shape.

Exit with a ranked list of useful and harmful protocol features.

### Phase 3: SAE observation and gating

- Capture open-model activations.
- Create counterfactual state labels.
- Train and test the predictive gate.

Exit when the gate beats prompt, logit and activation baselines on held-out
projects.

### Phase 4: SAE steering

- Select features on training tasks only.
- Run local positive and negative clamps.
- Measure collateral changes and final task success.

Exit with a causal result. Do not ship steering from this phase.

## Website report

Publish results only after the final analysis is frozen. Add a
`/research/mentat` page to the existing book-style website.

Use the current `Layout`, `Section`, `Note`, `Code` and `Ref` components. Read
all numbers from a generated summary file. Do not copy metrics into Astro
source by hand.

The page should show these results.

- Primary pass-rate contrast and interval.
- Model and harness pair matrix.
- Task-family effects.
- Tokens and time per solved task.
- Mentat query use and failure classes.
- SAE gate and steering results when available.
- Links to the exact benchmark and analysis commits.

The page must state task count, repetitions, budgets and exclusions beside the
main result.

## Risks

Generated tasks may favour the queries which generated them. Hand-authored
tasks and simple controls check this bias.

Hidden tests may accept a wrong patch. Review every unexpected pass and add a
test before the final freeze.

Model providers may update a named model. Store returned revision identifiers
and finish one comparison block in a short window.

Agents may discover hidden Mentat entry points in the plain image. Test the
image with the same shell policy before collecting results.

Tool access may change harness behaviour before any query. Protocol-only and
matched-text controls expose that effect.

SAE features may split across dictionary widths or fire on surface text. Hold
out projects and compare matched controls.

## Sources

- Jimenez and others,
  [SWE-bench](https://arxiv.org/abs/2310.06770), 2023. Executable repository
  tasks judged by tests.
- Yang and others,
  [SWE-agent](https://arxiv.org/abs/2405.15793), 2024. Agent-facing computer
  interfaces as an experimental factor.
- Zhang and others,
  [SWE-bench Live](https://arxiv.org/abs/2505.23419), 2025. Fresh task
  collection and reproducible execution images.
- Vats and Golev,
  [the scaffold effect](https://arxiv.org/abs/2607.22585), 2026. Model and
  harness pairs, cost, latency and paired-task intervals.
- Schick and others,
  [Toolformer](https://arxiv.org/abs/2302.04761), 2023. Learning when and how
  to call external tools.
- Bricken and others,
  [Towards Monosemanticity](https://transformer-circuits.pub/2023/monosemantic-features/index.html),
  2023. Sparse feature extraction and causal intervention.
- Templeton and others,
  [Scaling Monosemanticity](https://transformer-circuits.pub/2024/scaling-monosemanticity/index.html),
  2024. Large-model SAE features, code features and feature clamping.
- Lieberum and others,
  [Gemma Scope](https://arxiv.org/abs/2408.05147), 2024. Public SAEs across
  layers and model sizes.
- Wu and others,
  [AxBench](https://arxiv.org/abs/2501.17148), 2025. Direct comparisons among
  prompts, probes, SAE steering and other methods.
- Jørgensen and Hansen,
  [SAE steering with supervised feature selection](https://arxiv.org/abs/2605.31183),
  2026. A later result on the AxBench setting.
- Duan,
  [predicting SAE steering side effects](https://arxiv.org/abs/2606.08365),
  2026. Context and model dependence in intervention quality.
