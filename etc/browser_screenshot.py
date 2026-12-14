# Copyright 2018 The Servo Project Developers. See the COPYRIGHT
# file at the top-level directory of this distribution.
#
# Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
# http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
# <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
# option. This file may not be copied, modified, or distributed
# except according to those terms.


"""Render numbered HTML fixtures to PNG using the desktop browser."""
import argparse
from pathlib import Path
import subprocess
import tempfile

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-i", "--input", required=True, type=Path)
    parser.add_argument("-r", "--resolution", default="1024x740")
    parser.add_argument("-n", "--num-files", type=int, required=True)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/blanche"))
    parser.add_argument("--output", type=Path, default=Path("screenshots"))
    args = parser.parse_args()
    if args.num_files < 1:
        parser.error("num-files must be positive")
    args.output.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as profile:
        for index in range(args.num_files):
            page = (args.input / f"file{index}.html").resolve(strict=True)
            subprocess.run([args.binary.resolve(), "--headless", "--window-size", args.resolution,
                            "--temporary-storage", "--config-dir", profile, "--output",
                            args.output / f"output_image_{index}.png", page.as_uri()],
                           check=True, timeout=90)

if __name__ == "__main__":
    main()
