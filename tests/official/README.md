# Schemas of other protocols

Unchanged copies, used only to check that our translations have the right shape. **They keep their own licenses** and are not covered by the choice of license for Elastic Message.

| File | Source | Revision | License |
|---|---|---|---|
| `a2a.json` | [A2A](https://github.com/a2aproject/A2A), published at `a2a-protocol.org/latest/spec/a2a.json`; made from the project's proto file and not kept in its repository | As published on 2026-12-21; differs from the file of 1.0.1 | Apache-2.0 |
| `acp.json` | [Agent Client Protocol](https://github.com/agentclientprotocol/agent-client-protocol), `schema/v1/schema.json` | `4ae1273ee199` | Apache-2.0 |
| `mcp.json` | [Model Context Protocol](https://github.com/modelcontextprotocol/modelcontextprotocol), `schema/2026-07-28/schema.json` | `2bbace557bbf` | Apache-2.0 for some contributions and MIT for others, as [its license](MCP-LICENSE.txt) says; it does not say which |
| `cloudevents.json` | [CloudEvents](https://github.com/cloudevents/spec), `cloudevents/formats/cloudevents.json` | `54774e663ebb` | Apache-2.0 |

Checked on 2026-12-21: the three files with a revision are the same, byte for byte, as in those repositories. None of the four projects has a NOTICE file. The text of Apache-2.0 is in [LICENSE](../../LICENSE).
