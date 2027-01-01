using System.IdentityModel.Tokens.Jwt;
using System.Security.Claims;
using System.Text;
using Microsoft.AspNetCore.Authorization;
using Microsoft.AspNetCore.Mvc;
using Microsoft.IdentityModel.Tokens;

namespace Shop;

[ApiController]
[Authorize]
[Route("api/products")]
public class ProductsController(IProductService products) : ControllerBase
{
    [HttpGet]
    public async Task<List<Product>> All() => await products.All();

    [HttpGet("{id}")]
    public async Task<ActionResult<Product>> Find(int id)
    {
        var product = await products.Find(id);
        if (product == null)
        {
            return NotFound();
        }
        return product;
    }

    [AllowAnonymous]
    [HttpGet("count")]
    public async Task<int> Count(int least) => await products.Count(least);
}

[ApiController]
[Route("api/orders")]
public class OrdersController(IOrderService orders) : ControllerBase
{
    [Authorize(Roles = "admin")]
    [HttpGet]
    public async Task<List<Order>> All() => await orders.All();

    [Authorize]
    [HttpPost]
    public async Task<IActionResult> Add(Order order)
    {
        await orders.Add(order);
        return Ok();
    }
}

public record Login(string User, string Password);

[ApiController]
[Route("api/auth")]
public class AuthController(IConfiguration configuration) : ControllerBase
{
    [HttpPost("login")]
    public IActionResult SignIn(Login login)
    {
        if (login.Password != configuration["Jwt:Password"])
        {
            return Unauthorized();
        }
        var key = new SymmetricSecurityKey(Encoding.UTF8.GetBytes(configuration["Jwt:Key"]!));
        var token = new JwtSecurityToken(
            issuer: configuration["Jwt:Issuer"],
            audience: configuration["Jwt:Audience"],
            claims: [new Claim(ClaimTypes.Name, login.User)],
            expires: DateTime.UtcNow.AddMinutes(30),
            signingCredentials: new SigningCredentials(key, SecurityAlgorithms.HmacSha256));
        return Ok(new JwtSecurityTokenHandler().WriteToken(token));
    }
}
