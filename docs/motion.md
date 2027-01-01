# Motion

How things move in the desktop app. The values are in `crates/desktop/src/motion.rs`, and what is
not named there stands still. `crates/desktop/tests/motion.rs` checks these rules frame by frame.

Motion shows where something came from. If it does not show that, leave it out.

## What moves

| What | From where | How long |
| --- | --- | --- |
| What a tab shows | The side its tab is on, 12 points, while it fades in. What it replaces is gone at once. | 0.2 s, the fade 0.1 s |
| The tab of a Route that was opened | Nowhere: it fades in where it is. | 0.1 s |
| The tabs beside one that was closed with the pointer | Their old place. The closed one is gone at once. | 0.2 s |
| The buttons of a row and of a tab, when it is hovered | Nowhere: they fade in, and are gone at once. | 0.1 s |
| The mark of the selected choice, the knob of a switch | Its old place. | 0.2 s |
| The mark of recording in the row of a Mock Server | Nowhere: it fades in where it is, and out. | 0.2 s in, 0.06 s out |
| A dialog | Nowhere: it fades in where it is, and out. | 0.2 s in, 0.06 s out |
| A menu or a list of choices | Nowhere: it opens at once and fades out. | 0.06 s |
| A tooltip | What it names: Rune's own short fade, which goes away with less motion. | Rune's own |
| The mark in Restart and in the button of a Mock Server's row | Nowhere: it turns into a spinner when a start, a stop or a restart takes more than 0.4 s. | 0.2 s in, 0.06 s out |
| A notice above what is shown | The top edge, 6 points, while it fades in. What is under it takes its new place at once. | 0.2 s |
| A notice in the corner | The bottom edge, 12 points, while it fades in. | 0.2 s in, 0.06 s out |
| The rows around a dragged one | Their old place. The dragged row stays under the pointer. | 0.2 s |

Every curve is a spring without a bounce, so a new change starts from where the last one is. The
times are the ones given to the spring. What is left after them is too little to see. Only the
buttons of what is hovered have a timed curve, which takes as long with less motion.

## What never moves

- What the keyboard does. The whole change is there in the next frame. Only a notice in the corner
  still comes in, so that it is seen.
- Another Environment, Response, Data Bucket or Callback, and what the filter leaves.
- Another Route while one is shown. Only from the list of all Routes, Logs or Setup does a Route
  come from the side its tab is on.
- Folders and other folds. What was folded is under its title at once.
- Rows that are added, deleted or moved without dragging them.
- The row of a Mock Server that starts or stops, while the pointer is over the list or the keyboard is
  used in it. Only when both have left does it go to its group, so a second press at the same place
  is for the same Mock Server.
- New requests in Logs, the state of a Mock Server and its buttons. The dot of its row changes its
  colour at once.
  The button that was pressed stays as wide while the Mock Server starts or stops.
- A button that copies. It says "Copied" itself for 3 seconds and stays as wide, and nothing is added
  for it.
- Columns and windows that are resized, and colours when the theme changes.
- Anything on both sides of a change. A field does not go to another place because one there has the
  same key.

With the system's setting for less motion nothing changes its place. Fades stay, and Rune gives those
of a spring 0.18 s. What moves when it is switched on is at its end in the next frame.

## Adding motion

1. Say what it shows. Leave it out if it is for something done all day.
2. Use a function of `motion.rs`. Add one there if none fits, never a time or a distance elsewhere.
3. Move it sideways if the things lie side by side, up or down if they lie below each other.
4. Move whole blocks. Do not animate widths or heights, which lays out text again in each frame.
5. Add it to `tests/motion.rs` and to the table above.

The work for one frame has to stay under 8 ms with 500 Routes and 1,000 Transactions.
