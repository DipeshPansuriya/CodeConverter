# Third-party notices

The MIT license in `LICENSE` covers the code written for this project. Dependencies keep their
own licences (`cargo deny check licenses` lists and gates them; npm and NuGet packages used by
helpers and fixtures keep theirs).

Test fixtures describe public sample applications by name and commit, for example
`gothinkster/aspnetcore-realworld-example-app` (MIT) and
`nsidnev/fastapi-realworld-example-app` (MIT). Any material taken from such a project stays
under that project's licence.

## Excerpts and material from MIT sample applications

| Source | Where it appears |
|---|---|
| `gothinkster/aspnetcore-realworld-example-app`, Copyright (c) 2019 Thinkster | `spikes/b2wr/app/Conduit.cs`; labels in `fixtures/expected/` |
| `dotnet-architecture/eShopOnWeb`, Copyright (c) .NET Foundation and Contributors | code shown in the mockups under `docs/design/` |

Names and labels in `crates/conv-angular/tests/expected_realworld.txt` describe the Angular RealWorld sample
(`gothinkster`).

MIT License text for the material above:

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
