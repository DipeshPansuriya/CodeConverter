using System.Text.Json.Serialization;
using FluentValidation;

namespace Shop;

public static class Texts
{
    public const string Blank = "can't be blank";
    public const string Invalid = "is invalid";
}

public record Account(string? UserName, string? Email, string? Password, int Age);

public record Register(Account? User);

public class RegisterValidator : AbstractValidator<Register>
{
    public RegisterValidator()
    {
        RuleFor(x => x.User).NotNull();
        When(
            x => x.User != null,
            () =>
            {
                RuleFor(x => x.User.UserName).NotEmpty().WithMessage(Texts.Blank).MaximumLength(5);
                RuleFor(x => x.User.Email)
                    .Cascade(CascadeMode.Stop)
                    .NotEmpty()
                    .MaximumLength(8)
                    .EmailAddress()
                    .WithMessage(Texts.Invalid);
                RuleFor(x => x.User.Password).NotEmpty().MinimumLength(3).Length(2, 6);
                RuleFor(x => x.User.Age).NotEmpty().GreaterThan(17);
            }
        );
        RuleFor(x => x.User).NotNull().WithName("The user").Unless(x => x.User is not null);
    }
}

public record Names(string? ID, string? URLValue, string? userName, string? Some_Name, string? Line2Text);

public class NamesValidator : AbstractValidator<Names>
{
    public NamesValidator()
    {
        RuleFor(x => x.ID).NotEmpty();
        RuleFor(x => x.URLValue).NotEmpty();
        RuleFor(x => x.userName).NotEmpty();
        RuleFor(x => x.Some_Name).NotEmpty();
        RuleFor(x => x.Line2Text).NotEmpty();
    }
}

public record Suffix(string? A, string? B, bool On);

public class SuffixValidator : AbstractValidator<Suffix>
{
    public SuffixValidator()
    {
        RuleFor(x => x.A).NotNull().NotEmpty().When(x => x.On).MinimumLength(2);
        RuleFor(x => x.B)
            .NotNull()
            .NotEmpty()
            .When(x => x.On, ApplyConditionTo.CurrentValidator)
            .MaximumLength(2)
            .Unless(x => string.IsNullOrWhiteSpace(x.A), ApplyConditionTo.CurrentValidator);
    }
}

public record Pattern(string? Slug, string? Code, string? Pin);

public class PatternValidator : AbstractValidator<Pattern>
{
    public PatternValidator()
    {
        RuleFor(x => x.Slug).Matches("^[a-z0-9-]+$");
        RuleFor(x => x.Code).Matches(@"^[A-Za-z_.@ ]{2,4}\z");
        RuleFor(x => x.Pin).Matches("^[0-9]{4}$").WithName("Pin code");
    }
}

public record Item(string? Title, int Count);

public class ItemValidator : AbstractValidator<Item>
{
    public ItemValidator()
    {
        RuleFor(x => x.Title).NotEmpty();
        RuleFor(x => x.Count).GreaterThan(0);
    }
}

public record Basket(string[]? Tags, string[]? Codes, Item? First);

public class BasketValidator : AbstractValidator<Basket>
{
    public BasketValidator()
    {
        RuleForEach(x => x.Tags).NotEmpty().MaximumLength(3).EmailAddress();
        RuleForEach(x => x.Codes).Cascade(CascadeMode.Stop).NotEmpty().MinimumLength(2).EmailAddress();
        RuleFor(x => x.First).SetValidator(new ItemValidator()).When(x => x.Tags != null);
    }
}

public record Stops(string? A, string? B, Item? Item);

public class StopsValidator : AbstractValidator<Stops>
{
    public StopsValidator()
    {
        ClassLevelCascadeMode = CascadeMode.Stop;
        RuleLevelCascadeMode = CascadeMode.Stop;
        RuleFor(x => x.A).NotEmpty().MinimumLength(2);
        RuleFor(x => x.B).NotEmpty().MinimumLength(2);
        RuleFor(x => x.Item).NotNull();
    }
}

public record Deep(Account? User);

public class DeepValidator : AbstractValidator<Deep>
{
    public DeepValidator()
    {
        RuleFor(x => x.User.UserName).NotEmpty();
    }
}

public class Article
{
    private string[]? _tagList;
    private string? _title;
    private string? _bio;

    public string? Body { get; set; }

    public string[]? TagList
    {
        get => _tagList;
        set
        {
            _tagList = value;
            TagListSet = true;
        }
    }

    public string? Title
    {
        get => _title;
        set
        {
            _title = value?.Trim();
            TitleSet = true;
        }
    }

    public string? Bio
    {
        get { return _bio; }
        set => _bio = value ?? "";
    }

    [JsonIgnore]
    public bool TagListSet { get; private set; }

    [JsonIgnore]
    public bool TitleSet { get; private set; }
}

public record Change(Article? Article);

public class ChangeValidator : AbstractValidator<Change>
{
    public ChangeValidator()
    {
        RuleFor(x => x.Article).NotNull();
        RuleFor(x => x.Article.TagList).NotNull().When(x => x.Article is { TagListSet: true });
        RuleFor(x => x.Article.Title)
            .NotEmpty()
            .MaximumLength(4)
            .When(x => x.Article is { TitleSet: true });
        RuleFor(x => x.Article.Bio).NotNull().WithMessage(Texts.Blank);
    }
}
