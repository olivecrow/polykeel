# Send one job on stdin

Pipe a single JSON document and close the input stream.

From the package root send `{"interface_version":1,"request_id":"lamp","inputs":{"scene":"examples/desk-lamp/scene.json"},"params":{}}` to `polykeel check --request - --json`. Expect exit 0 and a true verdict. File paths now start at the working directory. Use a session for multiple calls.

[All features](../usage.md) · [Run a request file](file_jobs.md) · [Start a local session](stdio.md)
