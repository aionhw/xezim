PYTHON ?= python3
XEZIM ?= xezim

.PHONY: verify test offline xezim icarus paired directed clean

verify:
	sha256sum -c SHA256SUMS

test: verify offline
	$(PYTHON) -B directed/selftest.py

offline:
	$(PYTHON) -B replay.py

xezim:
	$(PYTHON) -B replay.py --engine xezim

icarus:
	$(PYTHON) -B replay.py --engine icarus

paired:
	$(PYTHON) -B replay.py --engine both

directed:
	mkdir -p .replay-output
	out=$$(mktemp -d .replay-output/directed.XXXXXX) && \
		$(PYTHON) -B directed/run.py "$$out/reference" --reference-only && \
		$(PYTHON) -B directed/run.py "$$out/paired" --xezim "$$(command -v "$(XEZIM)")"

clean:
	rm -rf -- .replay-output
