# How Elastic Message is maintained

[Ali Karim](https://github.com/alikarim) maintains Elastic Message and makes the final decisions on protocol changes, merges, and releases during the developer preview. Anyone can propose a change, review a pull request, or publish an independent implementation.

## What belongs in the protocol

Independent implementations need to agree on what a message means, who owes a response, and what happens when work stops. Those rules, their compatibility requirements, and the tests for them belong here. A conforming implementation can run without an account with a particular provider.

The repository also includes a reference broker, client, adapters, and documentation. A choice made by one implementation becomes a protocol requirement only through the [change process](specs/15-versioning.md#how-the-protocol-changes).

## How review works

- For a change in behavior, open an issue with a small example. Explain what existing implementations would observe and which version would be affected.
- Submit the specification and a failing test alongside the fix. Reviewers should check the example against both brokers where applicable. Record the decision and compatibility impact in the issue or pull request.
- The maintainer reviews incoming contributions. For changes to authority, recovery, or compatibility, seek a second human review and identify any remaining gaps before release.
- Automated tests and AI tools can assist authors and reviewers. Credit contributors accurately. Label a maintainer's own review as self-review. Claim independent review only when a different person has reviewed the change.

See [Contributing](CONTRIBUTING.md) for setup. Report security issues [privately](SECURITY.md).
