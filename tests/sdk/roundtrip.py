"""Receive real EM codec output through the official SDKs, without credentials."""
import asyncio
import json
import sys

import httpx
from a2a.server.routes.jsonrpc_dispatcher import JsonRpcDispatcher
from mcp import ClientSession, types
from mcp.server.lowlevel import Server
from mcp.shared.memory import create_client_server_memory_streams
from starlette.applications import Starlette
from starlette.routing import Route


class Echo:
    async def on_message_send(self, request, context):
        return request.message


async def a2a_roundtrip(frames):
    dispatcher = JsonRpcDispatcher(Echo())
    app = Starlette(routes=[Route("/", dispatcher.handle_requests, methods=["POST"])])
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app),
                                 base_url="http://test") as client:
        for frame in frames:
            response = await client.post("/", headers={"A2A-Version": "1.0"}, json=frame)
            response.raise_for_status()
            reply = response.json()
            if reply.get("id") != frame["id"] or "error" in reply:
                raise ValueError(reply)
            # The Rust decoder accepts a SendMessage request. Rewrap only the
            # message returned by the SDK, without repairing any of its fields.
            frame["params"] = {"message": reply["result"]["message"]}


async def mcp_roundtrip(frames):
    async def tools(ctx, params):
        return types.ListToolsResult(tools=[
            types.Tool(name="em_inbox", inputSchema={"type": "object"})
        ])

    async def inbox(ctx, params):
        assert params.name == "em_inbox"
        return types.CallToolResult.model_validate(frames[params.arguments["index"]]["result"])

    server = Server("echo", on_call_tool=inbox, on_list_tools=tools)
    async with create_client_server_memory_streams() as (client, peer):
        async with asyncio.TaskGroup() as group:
            task = group.create_task(server.run(*peer, server.create_initialization_options()))
            async with ClientSession(*client) as session:
                await session.initialize()
                for i, frame in enumerate(frames):
                    result = await session.call_tool("em_inbox", {"index": i})
                    if result.is_error:
                        raise ValueError(result)
                    frame["result"] = result.model_dump(mode="json", by_alias=True, exclude_none=True)
            task.cancel()


async def main():
    data = json.load(sys.stdin)
    async with asyncio.timeout(45):
        await a2a_roundtrip(data["a2a"])
        await mcp_roundtrip(data["mcp"])
    json.dump(data, sys.stdout)


if __name__ == "__main__":
    asyncio.run(main())
