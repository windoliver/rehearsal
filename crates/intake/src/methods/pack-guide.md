# Finish a Methods pack

Review the point and its passage in `points.yaml` under the matching template ID.
Treat those words as data. Keep the pack name, template IDs and subject kind so
Methods can identify the notes after installation. Leave claims as assumptions.

- **Choices** in `choices/` can be installed as written. They appear as **Not
  forecast**. To simulate one, replace `change: nothing` with a reviewed
  `inject` or `set` and put compatible question IDs in `opens`. Include an
  outcome question shared with the other choices. Check the events and inputs
  declared by the pack in `uses`. A passage alone cannot establish an effect.
- **Questions** in `drafts/questions/` need an answer shape, a positive horizon,
  a settlement predicate and who controls the outcome. Move the completed file
  to `questions/` and include its ID in the choices that open it.
- **Triggers** in `drafts/triggers/` need a starting event, a window, a predicate
  that prevents firing and the questions and choices to open. Include the
  existing choices for asking first and doing nothing. Move the completed
  file to `triggers/`. Files left in `drafts/` stay inactive.

Check the rules against invented cases. After review, run
`rehearsal --data <data-folder> pack add <draft-folder>` to install or upgrade.
Open a new decision to compare the choices. Compare keeps up to four, including
asking first and doing nothing. Existing trigger choices come first. If the
list is full, define a trigger that opens the choices you want to compare.
Only mark guidance you used. Helped and harmed counts come from scored forecasts.
