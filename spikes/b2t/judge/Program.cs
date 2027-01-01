// The .NET side of the cross-check: the calls of the known writer and hasher,
// one JSON command a line. Keys come from the environment, made for the run.
using System.Globalization;
using System.IdentityModel.Tokens.Jwt;
using System.Security.Claims;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using Microsoft.AspNetCore.Identity;
using Microsoft.Extensions.Options;
using Microsoft.IdentityModel.JsonWebTokens;
using JwtRegisteredClaimNames = System.IdentityModel.Tokens.Jwt.JwtRegisteredClaimNames;
using Microsoft.IdentityModel.Tokens;

var key = new SymmetricSecurityKey(Convert.FromBase64String(Environment.GetEnvironmentVariable("JUDGE_KEY")!));
var credentials = new SigningCredentials(key, SecurityAlgorithms.HmacSha256);
var old = Encoding.UTF8.GetBytes(Environment.GetEnvironmentVariable("JUDGE_OLD")!);
var parameters = new TokenValidationParameters
{
    ValidateIssuerSigningKey = true,
    ValidAlgorithms = [SecurityAlgorithms.HmacSha256],
    RequireSignedTokens = true,
    RequireExpirationTime = true,
    IssuerSigningKey = key,
    ValidateIssuer = true,
    ValidIssuer = "issuer",
    ValidateAudience = true,
    ValidAudience = "audience",
    ValidateLifetime = true,
    ClockSkew = TimeSpan.Zero,
};
var hasher = new PasswordHasher<object>(Options.Create(new PasswordHasherOptions { IterationCount = 210_000 }));
var self = new object();

static long Now() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

string Make(int who)
{
    ArgumentOutOfRangeException.ThrowIfNegativeOrZero(who);
    var validFor = TimeSpan.FromMinutes(5);
    DateTime IssuedAt() => DateTime.UtcNow;
    var claims = new[]
    {
        new Claim("conduit_token_version", "2"),
        new Claim(JwtRegisteredClaimNames.Sub, "user:" + who.ToString(CultureInfo.InvariantCulture)),
        new Claim(JwtRegisteredClaimNames.Jti, Guid.NewGuid().ToString()),
        new Claim(JwtRegisteredClaimNames.Iat,
            new DateTimeOffset(IssuedAt()).ToUnixTimeSeconds().ToString(),
            ClaimValueTypes.Integer64),
    };
    var jwt = new JwtSecurityToken("issuer", "audience", claims, DateTime.UtcNow,
        IssuedAt().Add(validFor), credentials);
    return new JwtSecurityTokenHandler().WriteToken(jwt);
}

PasswordVerificationResult Verify(string word, byte[] hash, byte[] salt)
{
    if (hash.Length == 64 && salt.Length == 16)
    {
        var bytes = Encoding.UTF8.GetBytes(word);
        var input = new byte[bytes.Length + salt.Length];
        bytes.CopyTo(input, 0);
        salt.CopyTo(input, bytes.Length);
        var expected = HMACSHA512.HashData(old, input);
        return CryptographicOperations.FixedTimeEquals(hash, expected)
            ? PasswordVerificationResult.SuccessRehashNeeded
            : PasswordVerificationResult.Failed;
    }
    return hash.Length == 0
        ? PasswordVerificationResult.Failed
        : hasher.VerifyHashedPassword(self, Convert.ToBase64String(hash), word);
}

string? line;
while ((line = Console.ReadLine()) != null)
{
    using var command = JsonDocument.Parse(line);
    var c = command.RootElement;
    string Text(string name) => c.GetProperty(name).GetString()!;
    object answer;
    try
    {
        switch (Text("op"))
        {
            case "make":
                var before = Now();
                var token = Make(c.GetProperty("id").GetInt32());
                answer = new { token, before, after = Now() };
                break;
            case "read":
                var now = Now();
                var read = await new JsonWebTokenHandler().ValidateTokenAsync(Text("token"), parameters);
                answer = new
                {
                    ok = read.IsValid,
                    now,
                    claims = read.IsValid
                        ? read.ClaimsIdentity.Claims.Select(x => new[] { x.Type, x.Value }).ToArray()
                        : null,
                };
                break;
            case "hash":
                answer = new { hash = Convert.ToBase64String(Convert.FromBase64String(hasher.HashPassword(self, Text("word")))) };
                break;
            case "verify":
                answer = new
                {
                    result = Verify(Text("word"), Convert.FromBase64String(Text("hash")),
                        Convert.FromBase64String(Text("salt"))).ToString(),
                };
                break;
            default:
                answer = new { error = "unknown" };
                break;
        }
    }
    catch (Exception e)
    {
        answer = new { error = e.GetType().Name };
    }
    Console.WriteLine(JsonSerializer.Serialize(answer));
    Console.Out.Flush();
}
