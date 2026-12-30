---
name: find-the-cause
description: Finds the cause of a bug before anything is changed. Use for a crash, a wrong result, a test that fails or fails only sometimes, or something that worked before.
license: AGPL-3.0-only
---
# Find the cause

A fix without a cause moves the bug somewhere else. Change nothing in the program until you
can explain what happens.

## 1. See it happen

- Write down what was expected and what happened instead, with the exact message.
- Make it happen yourself with one command. Make that command as short and as fast as you
  can.
- If it happens only sometimes, run it many times and count. "3 of 50" tells you later
  whether it is gone.
- If you cannot make it happen, say so. Collect what you need, such as a log, a version or
  the input, and ask for it.

## 2. Make it smaller

- Take away input, settings and steps until it stops. The last thing you took away matters.
- If it worked before, let Git find the change: `git bisect run` with your command.
- Follow the wrong value back to the first place where it is wrong. The place that crashes
  is often not the place with the mistake.

## 3. One guess at a time

- Write the guess as a sentence: "It fails because the cache still holds the old name."
- Think of a test that would prove it wrong, and run that.
- Change one thing between two runs. Take the change back when the guess was wrong.
- After three wrong guesses, stop and question what you took for granted: the version that
  really runs, the file that is really read, the order things really happen in.

## 4. Fix the cause

- Explain the bug so that every sign of it fits, also the odd ones.
- Write a test that fails now, and fails because of this bug.
- Make the smallest change that removes the cause. Do not catch the error to hide it, and
  do not wait longer to cover a race.
- Run the new test, the tests around it and the command from step 1. For a bug that came
  only sometimes, run it as often as before.
- Look for the same mistake in other places.

## 5. Report

Say what the cause was, what you changed, how you know that it is gone, and what you could
not check. Remove the extra logging you added.
