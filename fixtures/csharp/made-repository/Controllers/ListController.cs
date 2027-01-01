using Microsoft.AspNetCore.Mvc;
using Shop.Data;

namespace Shop.Controllers;

[ApiController]
[Route("api/lists")]
public class ListController(IRepository<Brand> brands, IRepository<Kind> kinds) : ControllerBase
{
    [HttpGet("brands")]
    public async Task<List<Brand>> Brands() => await brands.ListAsync();

    [HttpGet("kinds")]
    public async Task<List<Kind>> Kinds() => await kinds.ListAsync();
}
