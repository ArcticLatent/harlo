"""Harbor adapters: Harlo's server, OpenCode signed in with a ChatGPT plan, and Podman.

Harbor finds them by import path (`-a agents:Harlo`), with this folder on
PYTHONPATH. `run.py` sets that up, and hands each its sign-in as a file.
The files hold an access token and no refresh token: a copy that renewed the
sign-in would sign its owner out.
"""

import os
import shlex
from pathlib import Path

from harbor.agents.capabilities import AgentCapabilities
from harbor.agents.installed.base import BaseInstalledAgent, with_prompt_template
from harbor.agents.installed.claude_code import ClaudeCode
from harbor.agents.installed.opencode_v2 import OpenCodeV2
from harbor.environments.base import BaseEnvironment
from harbor.environments.podman import PodmanEnvironment
from harbor.models.agent.context import AgentContext

HERE = Path(__file__).resolve().parent
# Outside /logs, which Harbor copies to the host.
PRIVATE = "/opt/bench-private"


async def _private_file(agent, environment, local, remote):
    """Puts a file only the container's root can read at `remote`."""
    await agent.exec_as_root(environment, command=f"mkdir -p {PRIVATE} && chmod 700 {PRIVATE}")
    await environment.upload_file(Path(local), remote)
    await agent.exec_as_root(environment, command=f"chmod 600 {shlex.quote(remote)}")


class Podman(PodmanEnvironment):
    """Harbor's Podman, with commands run without a terminal, as Docker runs them.

    podman-compose gives a command a terminal unless told not to. Its line
    ends then break what Harbor reads back.
    """

    async def _run_docker_compose_command(self, command, *args, **kwargs):
        if command[0] == "exec":
            command = ["exec", "-T", *command[1:]]
        return await super()._run_docker_compose_command(command, *args, **kwargs)


class Harlo(BaseInstalledAgent):
    """Harlo's own server, as the app runs it, in Unattended mode."""

    capabilities = AgentCapabilities(reasoning_effort=True)
    AUTH = "HARLO_BENCH_HARLO_AUTH"  # names the file with its sign-in

    def __init__(self, *args, reasoning_effort=None, experimental="", rules=False, **kwargs):
        super().__init__(*args, **kwargs)
        self._effort = reasoning_effort
        self._experimental = experimental  # `experimental` keys to turn on or off: "todo=true,outline=false"
        self._rules = rules  # whether the project has an AGENTS.md: its guide for contributors

    @staticmethod
    def name() -> str:
        return "harlo"

    def get_version_command(self) -> str:
        return "/usr/local/bin/harlo-server --version"

    async def install(self, environment: BaseEnvironment) -> None:
        await environment.upload_file(Path(os.environ["HARLO_BENCH_SERVER"]), "/usr/local/bin/harlo-server")
        await self.exec_as_root(environment, command="chmod 755 /usr/local/bin/harlo-server")

    async def configure(self, environment: BaseEnvironment) -> None:
        await _private_file(self, environment, HERE / "drive.py", f"{PRIVATE}/drive.py")
        await _private_file(self, environment, os.environ[self.AUTH], f"{PRIVATE}/auth.json")
        if self._rules:
            await self.exec_as_agent(
                environment, command="cp docs/contributing.rst AGENTS.md && git add AGENTS.md && git commit -qm rules")

    @with_prompt_template
    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None:
        await self._upload_config_text(environment, content=instruction,
                                       remote_path="/tmp/harlo-instruction.txt", filename="instruction.txt")
        model = self.model_name + (f"#{self._effort}" if self._effort else "")
        await self.exec_as_agent(
            environment,
            command=f"python3 {PRIVATE}/drive.py {shlex.quote(model)} /tmp/harlo-instruction.txt "
                    f"{self.environment_logs_dir.as_posix()} {shlex.quote(self._experimental)} 2>&1 | tee {self.environment_logs_dir.as_posix()}/drive.txt")

    def populate_context_post_run(self, context: AgentContext) -> None:
        import usage
        total = usage.total(self.used(usage))
        context.n_input_tokens = total["prompt"]
        context.n_cache_tokens = total["read"]
        context.n_output_tokens = total["output"]

    def used(self, usage):
        return usage.harlo(self.logs_dir)


class HarloClaude(Harlo):
    """Harlo's server on a Claude model: it runs Claude Code, installed as Harbor's adapter for that does."""

    AUTH = "HARLO_BENCH_CLAUDE_AUTH"

    def __init__(self, *args, claude=None, **kwargs):
        super().__init__(*args, **kwargs)
        self._claude = ClaudeCode(logs_dir=self.logs_dir, version=claude)

    @staticmethod
    def name() -> str:
        return "harlo-claude"

    async def install(self, environment: BaseEnvironment) -> None:
        await self._claude.install(environment)
        await super().install(environment)

    def used(self, usage):
        return usage.claude(self.logs_dir)


class OpenCodePlan(OpenCodeV2):
    """Harbor's OpenCode V2 adapter, with a sign-in in place of an API key.

    Its data folder stays out of the logs, since the sign-in is in it; what
    the sessions used is copied to the logs by itself.
    """

    def _location_env(self) -> dict[str, str]:
        return {**super()._location_env(), "XDG_DATA_HOME": f"{PRIVATE}/xdg-data"}

    async def configure(self, environment: BaseEnvironment) -> None:
        await super().configure(environment)
        await _private_file(self, environment, os.environ["HARLO_BENCH_OPENCODE_AUTH"], f"{PRIVATE}/auth.json")
        await _private_file(self, environment, HERE / "opencode_usage.py", f"{PRIVATE}/usage.py")
        await self.exec_as_agent(
            environment, env=self._location_env(),
            command=f"{shlex.quote(self._executable)} auth import {PRIVATE}/auth.json >/dev/null 2>&1; "
                    f"code=$?; {shlex.quote(self._executable)} service stop >/dev/null 2>&1; rm {PRIVATE}/auth.json; exit $code")

    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None:
        try:
            await super().run(instruction, environment, context)
        finally:
            await self.exec_as_agent(
                environment,
                command=f"python3 {PRIVATE}/usage.py {PRIVATE}/xdg-data {self.environment_logs_dir.as_posix()}/usage.json")
