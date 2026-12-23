#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""Computer use benchmark. Windows only.

    python benchmarks/computer_use/run.py            you paste the prompt into any agent
    python benchmarks/computer_use/run.py --tools    no model: the time the tools need
    python benchmarks/computer_use/run.py --model M --endpoint URL    an unattended model run
"""

import argparse
import json
import os
import pathlib
import re
import statistics
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
WINDOW = "Order Desk"
PROGRAM = "OrderDesk.exe"
PROMPT = (HERE / "PROMPT.md").read_text(encoding="utf-8")


def build(folder):
    compiler = pathlib.Path(os.environ["SystemRoot"], "Microsoft.NET/Framework64/v4.0.30319/csc.exe")
    program = pathlib.Path(folder, PROGRAM)
    subprocess.run(
        [str(compiler), "-nologo", "-target:winexe", f"-out:{program}", str(HERE / "target.cs")],
        check=True,
    )
    return program


def result(file):
    for _ in range(50):
        try:
            return json.loads(file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            time.sleep(0.1)
    raise SystemExit("The test application wrote no result.")


def desktop(argentum, steps=None):
    """One call of the tool that the agent uses. Returns its text and seconds."""
    command = [argentum, "desktop", "run" if steps else "look", "--window", WINDOW, "--json"]
    if steps:
        command += ["--steps", json.dumps(steps), "--confirm", WINDOW]
    done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", timeout=60)
    try:
        answer = json.loads(done.stdout)
    except ValueError:
        raise SystemExit(done.stderr or done.stdout) from None
    if "result" not in answer:
        raise SystemExit(f"The tool refused: {done.stdout}")
    data = answer["result"]
    if data.get("stopped"):
        raise SystemExit(f"{data['stopped']}\n{data['text']}")
    return data["text"], data.get("elapsed_ms", 0) / 1000


def step(do, on, text=None):
    return {"do": do, "on": on} | ({"text": text} if text is not None else {})


def tools(argentum):
    """The whole task with the fewest calls that a perfect agent needs."""
    text, _ = desktop(argentum)
    rows = re.findall(r'item "([^"]+)"\ntext "\1"\ntext "(\d+)"', text)
    stock = {name: int(left) for name, left in rows}
    first, one = desktop(argentum, [
        step("set", "Customer", "Ada Lovelace"),
        step("set", "Email", "ada@example.com"),
        step("set", "Country", "Estonia"),
        step("check", "Gift wrap", "on"),
        step("press", "Express shipping"),
        step("set", "Note", "Leave at the door"),
        step("press", "Save order..."),
        step("press", 'button "OK"'),
        step("wait", "Order saved"),
        step("press", "Tools"),
        # A click on a menu item must work behind other windows too.
        step("click", "Settings..."),
        step("check", "Keep a backup", "on"),
        step("press", 'button "OK"'),
        step("press", "Open code..."),
        step("click", "Reveal"),
    ])
    code = re.search(r"Code (\d{4})", first)
    if not code:
        code = re.search(r"Code (\d{4})", desktop(argentum)[0])
    _, two = desktop(argentum, [
        step("set", "Reorder item", min(stock, key=stock.get)),
        step("set", 'edit "Code"', code[1]),
        step("press", "Finish"),
    ])
    return {"tool seconds": round(one + two, 2)}


def model(arguments, folder):
    """Runs Argentum with a database in memory. Only the test application is approved."""
    log = pathlib.Path(folder, "events.jsonl")
    workspace = pathlib.Path(folder, "workspace")  # the result file is not in it
    workspace.mkdir(exist_ok=True)
    command = [
        arguments.runner, PROGRAM, str(workspace), arguments.endpoint, arguments.model,
        arguments.limits, arguments.thinking, PROMPT,
    ]
    with log.open("wb") as output:
        try:
            subprocess.run(
                command, stdout=output, stderr=subprocess.STDOUT,
                timeout=arguments.timeout, check=False,
            )
        except subprocess.TimeoutExpired:
            pass
    return {"log": str(log)}


def attempt(arguments, program, folder, seed):
    file = pathlib.Path(folder, "result.json")
    place = ["behind"] if arguments.tools or arguments.model else []
    window = subprocess.Popen([str(program), str(file), str(seed), *place])
    try:
        result(file)
        time.sleep(0.5)
        start = time.monotonic()
        more = {}
        if arguments.tools:
            more = tools(arguments.argentum)
        elif arguments.model:
            more = model(arguments, folder)
        else:
            print(PROMPT)
            print("Paste the text above into the agent. This ends when the agent presses Finish,")
            print("or when you close the test application.\n")
            while window.poll() is None and not result(file)["finished"]:
                time.sleep(0.2)
        whole = round(time.monotonic() - start, 1)
        return result(file) | {"whole seconds": whole} | more
    finally:
        window.kill()
        window.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--tools", action="store_true")
    parser.add_argument("--model")
    parser.add_argument("--endpoint", default="http://127.0.0.1:8080/v1")
    parser.add_argument("--limits", default="16384,14336,2048,2048,512")
    parser.add_argument("--thinking", default="off")
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--argentum", default="argentum")
    parser.add_argument("--runner", default="target/debug/examples/computer_use_bench.exe",
                        help="built with: cargo build -p argentum-cli --example computer_use_bench")
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--output", help="keep the results and logs in this folder")
    arguments = parser.parse_args()
    if os.name != "nt":
        sys.exit("This benchmark needs Windows.")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temporary:
        keep = pathlib.Path(arguments.output or temporary).resolve()
        program = build(temporary)
        records = []
        for number in range(arguments.repeats):
            seed = arguments.seed + number
            folder = keep / f"run-{seed}"
            folder.mkdir(parents=True, exist_ok=True)
            record = attempt(arguments, program, folder, seed)
            records.append(record)
            passed = sum(record["checks"].values())
            print(f"run {seed}: {passed} of {len(record['checks'])} checks passed")
            for name, good in record["checks"].items():
                print(f"  {'pass' if good else 'FAIL'}  {name}")
            print(f"  finished: {'yes' if record['finished'] else 'no'}")
            print(f"  from the first change to Finish: {record['seconds']} s")
            print(f"  everything: {record['whole seconds']} s", flush=True)
            if "tool seconds" in record:
                print(f"  inside the tool: {record['tool seconds']} s")
        (keep / "results.json").write_text(json.dumps(records, indent=2), encoding="utf-8")
        if len(records) > 1:
            middle = statistics.median(record["whole seconds"] for record in records)
            whole = sum(all(r["checks"].values()) and r["finished"] for r in records)
            print(f"\n{whole} of {len(records)} runs right, median {middle} s")


if __name__ == "__main__":
    main()
