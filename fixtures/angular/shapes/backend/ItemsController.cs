using Microsoft.AspNetCore.Mvc;

namespace Shop;

[ApiController]
[Route("api/items")]
public class ItemsController : ControllerBase
{
    [HttpGet]
    public IActionResult List() => Ok(new[] { "a" });
}
