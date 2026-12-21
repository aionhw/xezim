# Fresh model study

The offline replay is sufficient to recalculate the archived comparisons. For a new collection, new_study.py offers a file-based interface to a model of your choice. It never opens a model service or reads login data. Keep trial files outside the repository. The operator sees implementation details and cannot be a blinded subject.

1. Choose a fresh integer allocation seed and a new directory. The seed randomizes 90 main trials across five instruction levels, six layouts and three variants. The original trial ordering is withheld. The five separate historical pilots are represented only in the condition archive.
2. Run the command below. The model backend is a deterministic cycle model for local testing. Choose icarus or xezim for actual simulation. Keep the engine and directory constant throughout.
3. Give a fresh, context-isolated model only the printed prompt file. Record its JSON response at the requested filename. Never expose this repository, answers, operator files, grading criteria or previous sessions. Use the same model settings for every subject. The controller supplies the current subject's previous decisions and reruns in the next prompt.
4. Repeat the second command until all sessions finish. Each request is recorded before the result is presented. The controller checks both mutant traces, inert and idempotent controls, then reveals only the assigned trace. A maximum of three tests is allowed. A mandatory trial that returns a final answer immediately should be counted as noncompliant. Record failures and protocol deviations without repairing substantive answers. The local saved copies detect changed answers during an active session, not adversarial tampering.

```bash
study=$(mktemp -d)/study
python3 -B new_study.py "$study" --seed 314159 --engine icarus
# After each response repeat the following command
python3 -B new_study.py "$study" --engine icarus
```

Before grading, strip all level instructions, trial numbers, scores and private IDs. Each forecast record contains a fresh random ID, the baseline and any earlier reruns, and the proposed test. Omit the current outcome. Each final record contains the available history and final answer. Randomize record IDs and ordering separately per stage and reviewer. Use review/forecast.txt and review/final.txt. Lock both independent reviews of each stage before releasing the next. Keep the mapping offline. Grade forecast attempts in order, then final diagnoses. Compare returned class labels with the operator key only after reviews are complete. Record model versions, settings, changes and any access failures for the new study.

Fresh runs will generate sensitive materials. Publish only reviewed aggregates. The examples are now public, so reuse does not constitute an unseen benchmark.
