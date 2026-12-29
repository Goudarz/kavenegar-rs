<div dir="rtl">

# kavenegar

[![crates.io](https://img.shields.io/crates/v/kavenegar.svg)](https://crates.io/crates/kavenegar)
[![docs.rs](https://docs.rs/kavenegar/badge.svg)](https://docs.rs/kavenegar)
[![CI](https://github.com/Goudarz/kavenegar-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Goudarz/kavenegar-rs/actions/workflows/ci.yml)
[![MSRV: Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![downloads](https://img.shields.io/crates/d/kavenegar.svg)](https://crates.io/crates/kavenegar)

کتابخانه‌ی غیرهمزمان (async) زبان **Rust** برای وب‌سرویس پیامکی
[کاوه‌نگار](https://iff.gg/4GQhL9).

**[English guide →](README.md)**

> [!NOTE]
> رابط کتابخانه ممکن است بین نسخه‌های `0.x` تغییر کند. پیش از ارتقا
> [راهنمای تغییرات](CHANGELOG.md) را بخوانید. برای گزارش خطای خواندن پاسخ،
> نمونه‌ای با دادهٔ ساختگی بنویسید. کلید، شماره تلفن، رمز یک‌بارمصرف و پاسخ واقعی را منتشر نکنید.

- پوشش هر ۳۲ مسیر [مستندات REST](https://kavenegar.com/rest.html)
- پشتیبانی اختیاری از هشت مسیر [مدیریت مشتریان](https://kavenegar.com/customers.html) برای حساب‌های والد واجد شرایط
- کدهای وضعیت به‌صورت type-safe، بدون اینکه کدهای مربوط به کاوه‌نگار برنامه‌تان را بشکند
- خطاهای رایج پیش از مصرف درخواست گرفته می‌شوند
- بدون وابستگی اضافه، TLS پیش‌فرض `rustls` است و به OpenSSL سیستم نیاز ندارد

## فهرست

- [نصب](#نصب)
- [گرفتن کلید API](#گرفتن-کلید-api)
- [شروع سریع](#شروع-سریع)
- [راهنمای استفاده](#راهنمای-استفاده)
  - [ارسال پیامک](#ارسال-پیامک)
  - [کد یکبار مصرف (OTP)](#کد-یکبار-مصرف-otp)
  - [بررسی وضعیت تحویل](#بررسی-وضعیت-تحویل)
  - [تماس صوتی (TTS)](#تماس-صوتی-tts)
  - [اعتبار حساب](#اعتبار-حساب)
  - [دریافت پیامک](#دریافت-پیامک)
  - [لیست سیاه](#لیست-سیاه)
  - [مدیریت رسانه](#مدیریت-رسانه)
  - [مدیریت الگوها](#مدیریت-الگوها)
  - [مدیریت مشتریان](#مدیریت-مشتریان)
- [مدیریت خطاها](#مدیریت-خطاها)
- [صفحه‌بندی](#صفحه‌بندی)
- [همه‌ی متدها](#همهی-متدها)
- [Feature flags](#feature-flags)
- [تست کردن](#تست-کردن)
- [امنیت](#امنیت)
- [نکته‌های مهم](#نکتههای-مهم)
- [لایسنس](#لایسنس)

## نصب

</div>

```bash
cargo add kavenegar
cargo add tokio --features macros,rt-multi-thread
```

<div dir="rtl">

یا دستی در `Cargo.toml`:

</div>

```toml
[dependencies]
kavenegar = "0.2"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

<div dir="rtl">

به Rust نسخه‌ی `۱.۸۸` یا بالاتر نیاز دارد.

## گرفتن کلید API

در [kavenegar.com](https://iff.gg/4GQhL9) نام‌نویسی کنید، همچنین می‌توانید از بخش تنظیمات » تنظیمات امنیتی، به **API KEY** حساب کاربری خود دسترسی داشته باشید.

کلید را داخل سورس‌کد ننویسید. از متغیر محیطی بخوانید:

</div>

```bash
export KAVENEGAR_API_KEY=کلید-شما
```

<div dir="rtl">

## شروع سریع

</div>

```rust
use kavenegar::Kavenegar;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Kavenegar::builder(std::env::var("KAVENEGAR_API_KEY")?).build()?;

    let sent = client.sms().send(["09177788155"], "سلام دنیا").await?;
    for msg in sent {
        println!("شناسه پیام {}", msg.message_id);
    }

    Ok(())
}
```

<div dir="rtl">

کلاینت را یک بار بسازید و همه‌جا استفاده کنید. هر جایی خواستید کپی‌ش کنید و کپی‌ها از
یک connection pool مشترک استفاده می‌کنند، پس آن را در state برنامه نگه دارید،
نه اینکه برای هر درخواست یکی بسازید.

## راهنمای استفاده

متدهایی که پارامتر اختیاری دارند یک builder برمی‌گردانند. هرچه لازم دارید تنظیم
کنید و بعد خود builder را `await` کنید؛ متد جداگانه‌ای برای ارسال لازم نیست.

### ارسال پیامک

</div>

```rust
// ساده
let sent = client.sms().send(["09177788155"], "سلام").await?;

// با تنظیمات بیشتر
use kavenegar::MessageType;

let sent = client
    .sms()
    .send(["09177788155", "09111234567"], "کد شما: ۱۲۳۴")
    .sender("30004346")               // خط اختصاصی
    .message_type(MessageType::Flash) // نمایش فوری روی صفحه
    .tag("signup")                    // برای دسته‌بندی در گزارش‌ها
    .await?;

// رسانه روی خط پیام‌رسان، یا جریان ارسال به‌جای یک خط
let sent = client
    .sms()
    .send(["09177788155"], "فاکتور شما")
    .media_id(&media.id)              // شناسه‌ای که client.media().upload(..) داده
    .policy("night-flow")             // جریان ارسالی که در پنل تعریف کرده‌اید
    .await?;

// پیام متفاوت برای هر گیرنده، در یک درخواست
let sent = client
    .sms()
    .send_array(
        ["09177788155", "09131234567"],
        ["پیام اول", "پیام دوم"],
    )
    .sender("10004346")               // اینجا اجباری است؛ یا با .senders([...]) برای هر پیام
    .await?;
```

<div dir="rtl">

### کد یکبار مصرف (OTP)

برای کد ورود، به‌جای پیامک معمولی از این استفاده کنید. الگویی را که در پنل ثبت
کرده‌اید می‌فرستد، به خط اختصاصی نیاز ندارد و به کاربرانی که تبلیغات را مسدود
کرده‌اند هم می‌رسد.

</div>

```rust
let sent = client
    .verify()
    .lookup("09177788155", "verify-login", "48391")
    .await?;
```

<div dir="rtl">

متن پیام داخل الگو است و شما فقط توکن را می‌فرستید:

</div>

```text
کد ورود شما %token است
```

<div dir="rtl">

هر الگو می‌تواند تا پنج جایگزین داشته باشد:

</div>

```rust
let sent = client
    .verify()
    .lookup("09177788155", "order-shipped", "48391")
    .token2("شیراز")
    .token10("گودرز جعفری")   // token10 تا ۵ فاصله و token20 تا ۸ فاصله را قبول می‌کنند
    .await?;
```

<div dir="rtl">

برای اینکه کد با تماس صوتی خوانده شود:

</div>

```rust
use kavenegar::VerifyChannel;

let sent = client
    .verify()
    .lookup("09177788155", "verify-login", "48391")
    .channel(VerifyChannel::Call)
    .await?;
```

<div dir="rtl">

### بررسی وضعیت تحویل

ارسال غیرهمزمان است، پس وضعیت بلافاصله بعد از ارسال «در صف» است. با شناسه‌ی پیام
دوباره سراغش بروید:

</div>

```rust
let statuses = client.sms().status([sent.message_id]).await?;

for m in statuses {
    println!("{}: {}", m.message_id, m.status);

    if m.status.is_delivered() {
        println!("  رسید");
    } else if m.status.is_final_failure() {
        println!("  قطعاً شکست خورد، دیگر بررسی نکنید");
    } else if m.status.is_pending() {
        println!("  هنوز در راه است");
    }
}
```

<div dir="rtl">

### تماس صوتی (TTS)

</div>

```rust
let calls = client
    .call()
    .text_to_speech(["09177788155"], "سفارش شما ارسال شد")
    .await?;
```

<div dir="rtl">

### اعتبار حساب

</div>

```rust
let info = client.account().info().await?;
println!("{} ریال باقی‌مانده", info.remaining_credit);
```

<div dir="rtl">

### دریافت پیامک

</div>

```rust
// تا ۱۰۰ پیام خوانده‌نشده را می‌گیرد و خوانده علامت می‌زند.
// هر پیام فقط یک بار برمی‌گردد.
let received = client.sms().receive("3000202030").await?;

// همین کار، ۲۰۰ تا در هر صفحه، با بازه‌ی زمانی و شمارنده‌ی صفحه.
// این هم پیام‌هایی را که برمی‌گرداند خوانده علامت می‌زند.
let page = client.sms().inbox_paged("3000202030").unread().await?;
```

<div dir="rtl">

### لیست سیاه

کسانی که با کلمه‌ی لغو پاسخ می‌دهند، روی همان خطی که به آن پاسخ داده‌اند مسدود
می‌شوند، به همین دلیل همه‌ی این متدها اول شماره‌ی خط را می‌گیرند.

</div>

```rust
let page = client.line().blocked("10004346").await?;

let results = client.line().block("10004346", ["09177788155"]).await?;   // تا ۲۰۰ شماره
let done = client.line().unblock("10004346", ["09177788155"]).await?;    // تا ۵۰ شماره
println!("{}", done.message);

let results = client.line().is_blocked("10004346", ["09177788155"]).await?;
if !matches!(results.as_slice(), [entry]
    if entry.receptor == "09177788155" && entry.status.is_confirmed_clear())
{
    println!("به این شماره پیامک نفرستید");
}
```

<div dir="rtl">

### مدیریت رسانه

برای خطوط پیام‌رسان، نام فایل را بدون مسیر وارد کنید. نوع MIME باید با پسوند
مطابقت داشته باشد. سقف حجم تصویر JPEG یا GIF برابر ۱۰ مِبی‌بایت و سقف حجم
ویدیوی MP4 برابر ۲۰ مِبی‌بایت است. سرور محدودیت ۶۰ ثانیهٔ ویدیو را بررسی می‌کند.

</div>

```rust
let bytes = tokio::fs::read("photo.jpg").await?;
let media = client.media().upload("photo.jpg", bytes).await?;
println!("شناسه رسانه: {}", media.id);

let page = client.media().list().await?;
let one = client.media().get(&media.id).await?;
client.media().delete(&media.id).await?;
```

<div dir="rtl">

### مدیریت الگوها

الگوهای اعتبارسنجی را به‌جای پنل، از داخل کد مدیریت کنید.

</div>

```rust
use kavenegar::{SendMethod, SourceType};

let template = client
    .verify()
    .add_template("LoginOtp", SourceType::Website, SendMethod::Sms)
    .source_url("https://example.com")
    .source_name("Example")
    .text_message("کد ورود شما %token است")
    .await?;

let page = client.verify().templates().await?;
let one = client.verify().template(template.id).await?;
let copy = client.verify().clone_template("LoginOtpV2").from_id(template.id).await?;
client.verify().delete_template(template.id).await?;
```

<div dir="rtl">

نمایندگان فروش می‌توانند روی الگوهای کاربر زیرمجموعه هم کار کنند:

</div>

```rust
let page = client
    .verify()
    .templates()
    .sub_account_api_key(std::env::var("KAVENEGAR_CHILD_KEY")?)
    .await?;
```

<div dir="rtl">

### مدیریت مشتریان

قابلیت `customers` را فقط روی سرور قابل اعتماد و با کلید حساب والد فعال کنید.
این قابلیت در تنظیمات پیش‌فرض و در `full` غیرفعال است.

</div>

```toml
kavenegar = { version = "0.2", features = ["customers"] }
```

```rust
let customer = client.customers().fetch_by_local_id("order-42").await?;
let child = kavenegar::Kavenegar::builder(customer.api_key()).build()?;
```

<div dir="rtl">

پاسخ می‌تواند کلید مشتری را داشته باشد. کتابخانه هش رمز را نادیده می‌گیرد و
اطلاعات مشتری را در `Debug` چاپ نمی‌کند. برای تشخیص خطا از `ApiError::status()`
استفاده کنید. متن خطا و بدنهٔ عیب‌یابی در این مسیرها همیشه خالی می‌مانند.

مبلغ `charge_credit` به ریال است. عدد مثبت اعتبار مشتری را افزایش می‌دهد و عدد
منفی از آن کم می‌کند. پس از قطع ارتباط، ابتدا سابقهٔ تراکنش یا وضعیت کلید را
بررسی کنید. تکرار عملیات می‌تواند مبلغ را دوباره منتقل کند یا کلید تازه را عوض کند.
تست‌ها روی سرور محلی انجام شده‌اند. پیش از فعال‌سازی عملیات نوشتن، رفتار حساب
خود را با ارائه‌دهنده بررسی کنید.

برای حساب بدون انقضا، تاریخ `9999/12/31` با یا بدون ساعت صفر به مقدار صفر تبدیل می‌شود. در پاسخ موفق با اطلاعات ناقص، خطای `Error::IncompleteCustomer { method, key }` کلید معتبر را نگه می‌دارد. با `key.api_key()` کلید را در محل امن ذخیره کنید و قبل از تکرار عملیات، وضعیت حساب را بررسی کنید. اعتبار نامعلوم صفر فرض نمی‌شود.

در خطای `Error::IncompleteCustomerList`، فیلد `customers` حساب‌های سالم و `invalid_indices` ردیف‌های نامعتبر را نشان می‌دهد. هر عضو `recovered_keys` شامل شمارهٔ ردیف اصلی از صفر و کلید قابل بازیابی همان ردیف است. هویت مشتری را جداگانه تأیید کنید و کلیدها را در لاگ ننویسید.

## مدیریت خطاها

کاوه‌نگار بیشتر خطاها را با **HTTP 200** و یک کد وضعیت داخل بدنه گزارش می‌کند،
پس روی `Error::Api` تطبیق بدهید، نه روی وضعیت HTTP.

</div>

```rust
use kavenegar::{ApiStatus, Error};

match client.sms().send(["09177788155"], "سلام").await {
    Ok(sent) => println!("{} پیام در صف", sent.len()),

    Err(Error::Api(e)) if e.status() == ApiStatus::InsufficientCredit => {
        eprintln!("اعتبار کافی نیست");
    }
    Err(Error::Api(e)) if e.status() == ApiStatus::InvalidReceptor => {
        eprintln!("شماره گیرنده نامعتبر است");
    }
    Err(e) if e.is_retryable() => {
        eprintln!("پیش از تلاش دوباره وضعیت تحویل را بررسی کنید. {e}");
    }
    Err(e) => return Err(e),
}
```

<div dir="rtl">

هر کد مستند شده یک variant با نام مشخص دارد. کدهایی که کاوه‌نگار بعداً اضافه کند
به‌صورت `ApiStatus::Other(i32)` می‌آیند و باعث خطای parse نمی‌شوند، یعنی
برنامه‌ی شما با تغییرات سمت سرور نمی‌شکند.

`is_retryable()` احتمال موقتی بودن خطا را نشان می‌دهد. پیش از تکرار عملیات،
وضعیت درخواست قبلی را بررسی کنید. کد ۵۰۳ در پاسخ API به معنی تکراری بودن
شناسهٔ مشتری است. خطای HTTP 503 بدون خطای API می‌تواند موقتی باشد.

اگر سرویس موفقیت اعلام کند و رسیدها ناقص باشند، `Error::UnconfirmedSend { method, message_ids }` شناسه‌های معتبر را به ترتیب پاسخ نگه می‌دارد. وضعیت این شناسه‌ها را استعلام کنید. از روی ترتیب نمی‌توان گیرندهٔ بدون رسید را تشخیص داد. ارسال گروهی را خودکار تکرار نکنید.

در مسدودی، قالب‌های متداول شمارهٔ موبایل ایران یکسان شناخته می‌شوند. اگر خط یا گیرنده واقعاً متفاوت باشد، `Error::IncompleteBlockResults { results }` رکوردهای تأییدنشده را نگه می‌دارد. پیش از هر اقدامی، وضعیت خط اصلی را دوباره بررسی کنید.

کد وضعیت ۱۰۰ هم می‌تواند ناشی از
پایان مهلت استعلام باشد. وضعیت را تا ۴۸ ساعت با شناسهٔ پیام یا تا ۱۲ ساعت با
شناسهٔ محلی بررسی کنید. برای تفسیر کد جداگانهٔ علت لغو در جدول ۴ راهنمای REST
از `CancellationReason::from(code)` استفاده کنید.

بعضی اشتباه‌ها اصلاً به سرور نمی‌رسند و هزینه‌ای برایتان ندارند:

</div>

```rust
// دو گیرنده ولی یک پیام
let err = client
    .sms()
    .send_array(["09121234567", "09131234567"], ["فقط یکی"])
    .sender("10004346")
    .await;
// -> InvalidParameter { parameter: "messages", .. }

// «شماره‌ای» که در واقع دو شماره است و در فرم ثبت‌نام وارد شده
let err = client.verify().lookup("09121234567,09131234567", "verify-login", "4839").await;
// -> InvalidParameter { parameter: "receptor", .. }
```

<div dir="rtl">

## صفحه‌بندی

متدهای لیستی یک `Page<T>` برمی‌گردانند که مثل یک slice رفتار می‌کند و
شمارنده‌های لازم برای رفتن به صفحه‌ی بعد را هم دارد:

</div>

```rust
let mut page = client.verify().templates().await?;

loop {
    for template in &page {
        println!("{}", template.name);
    }

    let Some(next) = page.next_page() else { break };
    page = client.verify().templates().page(next).await?;
}
```

<div dir="rtl">

## همه‌ی متدها

| سرویس | متدها |
| --- | --- |
| `sms()` | `send`، `send_array`، `status`، `status_by_local_id`، `status_by_receptor`، `select`، `select_outbox`، `latest_outbox`، `count_outbox`، `cancel`، `receive`، `inbox_paged`، `count_inbox` |
| `verify()` | `lookup`، `templates`، `template`، `add_template`، `update_template`، `clone_template`، `delete_template` |
| `call()` | `text_to_speech` |
| `account()` | `info`، `config`، `update_config` |
| `line()` | `blocked`، `block`، `unblock`، `is_blocked` |
| `media()` | `upload`، `list`، `get`، `delete` |
| `utils()` | `server_time` |
| `customers()` (اختیاری) | `add`، `update`، `fetch`، `fetch_by_local_id`، `list`، `charge_credit`، `set_status`، `renew_key` |

## Feature flags

تنظیمات پیش‌فرض سرویس‌های اصلی پیام‌رسانی و `rustls-tls` را فعال می‌کند.

اگر می‌خواهید فقط بخشی که استفاده می‌کنید کامپایل شود، پیش‌فرض‌ها را خاموش کنید
و سرویس‌های موردنظر را نام ببرید. برای HTTPS در کلاینت داخلی یکی از قابلیت‌های TLS را انتخاب کنید. در غیر این صورت `build()` خطای `MissingTlsBackend` می‌دهد. HTTP محلی برای تست همچنان کار می‌کند.

</div>

```toml
kavenegar = { version = "0.2", default-features = false, features = ["sms", "verify", "rustls-tls"] }
```

<div dir="rtl">

| Feature | پیش‌فرض | چه چیزی را فعال می‌کند |
| --- | --- | --- |
| `full` | ✅ | سرویس‌های اصلی به‌جز `customers` |
| `sms` | ✅ | `client.sms()` |
| `verify` | ✅ | `client.verify()` |
| `call` | ✅ | `client.call()` |
| `account` | ✅ | `client.account()` |
| `customers` | ❌ | `client.customers()` |
| `line` | ✅ | `client.line()` |
| `media` | ✅ | `client.media()` — وابستگی `multipart` را اضافه می‌کند |
| `utils` | ✅ | `client.utils()` |
| `rustls-tls` | ✅ | TLS با `rustls`، بدون نیاز به OpenSSL سیستم |
| `native-tls` | ❌ | TLS با کتابخانه‌ی خود سیستم‌عامل |

چند ترکیب آماده:

</div>

```toml
# فقط OTP — کوچک‌ترین بیلد مفید
kavenegar = { version = "0.2", default-features = false, features = ["verify", "rustls-tls"] }

# سرویس‌های اصلی بدون رسانه و وابستگی multipart
kavenegar = { version = "0.2", default-features = false, features = [
    "sms", "verify", "call", "account", "line", "utils", "rustls-tls",
] }

# کامل، ولی روی TLS سیستم به‌جای rustls
kavenegar = { version = "0.2", default-features = false, features = ["full", "native-tls"] }
```

<div dir="rtl">

### قالب پاسخ و محدودیت ارسال

کلاینت برای همهٔ سرویس‌ها پاسخ JSON درخواست می‌کند. هنگام ساخت کلاینت مشترک می‌توانید تعداد گیرنده‌ها را محدود کنید.

```rust
let client = kavenegar::Kavenegar::builder(std::env::var("KAVENEGAR_API_KEY")?)
    .send_limit(30, std::time::Duration::from_secs(60))
    .build()?;
```

در این مثال، کلاینت و تمام کپی‌هایش در هر بازهٔ ثابت ۶۰ ثانیه‌ای حداکثر برای ۳۰ گیرنده درخواست پیامک، اعتبارسنجی یا تماس می‌فرستند. هر گیرنده در هر تلاش یک بار حساب می‌شود، حتی اگر نتیجه نامعلوم باشد. محدودیت پیش‌فرض خاموش است و ساخت کلاینت جدید شمارنده را از نو شروع می‌کند. تعداد بخش‌های پیام، مسیر جایگزین و هزینه را جداگانه کنترل کنید.

## تست کردن

**اول وضعیت حساب را بررسی کنید.** این فقط خواندنی است و هزینه‌ای ندارد:

</div>

```bash
export KAVENEGAR_API_KEY=کلید-شما
cargo run --example diagnose
```

<div dir="rtl">

ساعت سرور، اعتبار، الگوها، لیست ارسال‌ها و رسانه‌ها را بررسی می‌کند و خیلی ساده
می‌گوید چه چیزی کار می‌کند و چه چیزی را باید درست کنید:

</div>

```text
server clock          ... ok — unix 1788500537
account info          ... ok — 250000 Rials, expires 1798500537
verify templates      ... ok — 2 registered
recent outbox         ... skipped — needs an IP allowlist entry (407)
media library         ... ok — 0 file(s)
```

<div dir="rtl">

**تست‌های آفلاین** به کلید و اینترنت نیاز ندارند. یک سرور HTTP آزمایشی داخل خود
پروسه اجرا می‌کنند:

</div>

```bash
cargo test
```

<div dir="rtl">

**تست‌های واقعی** با API اصلی کار می‌کنند و `#[ignore]` هستند تا تصادفاً اجرا
نشوند. تست‌های `readonly` هیچ هزینه‌ای ندارند، از همان‌ها شروع کنید:

</div>

```bash
export KAVENEGAR_API_KEY=کلید-شما
cargo test --test live -- --ignored readonly --nocapture
```

<div dir="rtl">

این‌ها ساعت سرور، اعتبار حساب، لیست الگوها و درست گزارش‌شدن کلید نامعتبر را
بررسی می‌کنند.

تست‌های ارسال، پیام واقعی می‌فرستند و **اعتبار مصرف می‌کنند**:

</div>

```bash
export KAVENEGAR_TEST_RECEPTOR=09177788155
export KAVENEGAR_TEST_SENDER=10004346        # اختیاری
export KAVENEGAR_TEST_TEMPLATE=verify-login  # اختیاری
cargo test --test live -- --ignored sending --nocapture --test-threads=1
```

<div dir="rtl">

تستی که متغیر محیطی‌اش تنظیم نشده باشد، به‌جای شکست‌خوردن با یک پیام خودش را رد
می‌کند.

**نمونه‌ها** سریع‌ترین راه بررسی دستی هستند:

</div>

```bash
cargo run --example send_sms -- 09177788155 "سلام"
cargo run --example send_otp -- 09177788155 verify-login
```

<div dir="rtl">

**هرچه CI بررسی می‌کند**، اگر بخواهید محلی اجرا کنید:

</div>

```bash
cargo fmt --all --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked --all-features
cargo doc --locked --all-features --no-deps
cargo audit --deny warnings
cargo deny --all-features --locked check
```

<div dir="rtl">

## امنیت

کاوه‌نگار کلید API را داخل مسیر URL می‌گذارد. فقط از نشانی پیش‌فرض یا سروری
مطمئن استفاده کنید. کلاینت داخلی حداقل TLS 1.2 را الزامی می‌کند، تغییر مسیر را
دنبال نمی‌کند و HTTP را فقط برای loopback و بدون پراکسی خودکار می‌پذیرد.
اگر `reqwest::Client` خودتان را می‌دهید، تنظیم TLS، پراکسی، زمان انتظار و
غیرفعال‌کردن تغییر مسیر و تلاش مجدد خودکار با شماست. نشانی کامل درخواست را در لاگ ذخیره نکنید.

`Display` و `Debug` خطاها متن دریافتی از سرور و بدنهٔ پاسخ را چاپ نمی‌کنند.
`ApiError::message()` ممکن است دادهٔ شخصی داشته باشد. تنها در محیط خصوصی،
برای دیدن بخش کوتاهی از بدنهٔ خطا، کلاینت را با
`Kavenegar::builder(key).diagnostic_bodies(true).build()?` بسازید.
برای همهٔ درخواست‌های `verify` و مدیریت مشتری حتی با این تنظیم بخشی از بدنهٔ خطا ذخیره نمی‌شود. به‌جای متن خطای سرویس در `verify` مقدار `[REDACTED]` و در مدیریت مشتری رشتهٔ خالی برمی‌گردد.

حداکثر حجم پاسخ ۸ مِبی‌بایت و سقف هر فهرست ۵۰ هزار رکورد است. شماره‌ها
پیش از ارسال بررسی می‌شوند. محدودیت تعداد درخواست‌ها و زمان انقضای رمز یک‌بارمصرف
را در برنامهٔ خود اعمال کنید. جزئیات و راه گزارش خصوصی در [SECURITY.md](SECURITY.md) آمده است.

## نکته‌های مهم

- اگر آپلود بدون شناسهٔ معتبر تأیید شود، `Error::UnconfirmedUpload` برمی‌گردد. پیش از بارگذاری دوباره، فهرست رسانه‌ها را بررسی کنید.
- برای سازگاری با الگوهای قدیمی، `lookup` و نام الگوی مبدأ در کپی از زیرخط پشتیبانی می‌کنند. زیرخط در نام جدید و مقدار توکن همچنان مجاز نیست.
- برای تماس صوتی، کلاینت سقف ۱۸۰۰ نویسهٔ یونیکد را اعمال می‌کند. در راهنمای سرویس سقف مستقلی برای متن تماس ذکر نشده است.

- سقف متن هر پیام ۱۸۰۰ نویسه است. برای پیام‌رسان داخلی با پیوست رسانه یا با `.domestic_messenger()` تا ۴۰۰۰ نویسه مجاز است. این گزینه فقط برای حالتی است که همهٔ خطوط ممکن پیام‌رسان داخلی هستند و مسیریابی را عوض نمی‌کند. برای `message_type` با خط مشخص و بدون سیاست ارسال از خط ۳۰۰۰ استفاده کنید.
- در صورت کمبود رسید، پیش از تکرار ارسال، وضعیت را استعلام کنید. برای تأیید نبود مسدودی، شمارهٔ برگشتی را بررسی کنید و از `is_confirmed_clear()` استفاده کنید. وضعیت ناشناخته مجوز ارسال نیست.

- **تاریخ‌ها** به فرمت Unix time (ثانیه) هستند، دقیقاً همان‌طور که API می‌فرستد.
  اگر نوع تقویمی می‌خواهید با `chrono` یا `jiff` یا هر مورد دیگری تبدیل کنید؛ این کتابخانه هیچ
  وابستگی تاریخ اضافه نمی‌کند. `client.utils().server_time()` ساعت خود
  کاوه‌نگار را می‌خواند.
- **هزینه‌ها** به ریال هستند.
- وقتی هر دو تاریخ را تعیین می‌کنید، بازهٔ `status_by_receptor`، `select_outbox`، `count_inbox` و `count_outbox` تا ۲۴ ساعت و بازهٔ `inbox_paged` تا ۴۸ ساعت مجاز است.
- برای توکن اصلی در `VerifyChannel::Call` از رقم‌های انگلیسی استفاده کنید.
- **خواندن صندوق دریافت پیام‌ها را خوانده علامت می‌زند.** هم `sms().receive()`
  و هم `sms().inbox_paged()` پیام‌هایی را که برمی‌گردانند خوانده علامت می‌زنند،
  پس درخواست دوباره‌ی پیام‌های خوانده‌نشده همان‌ها را برنمی‌گرداند. قبل از پردازش
  ذخیره‌شان کنید. در `inbox_paged` پیش‌فرض «خوانده‌نشده» است و `total_count`
  تعداد باقی‌مانده را نشان می‌دهد. بعد از هر دستهٔ کامل ۲۰۰ تایی، دوباره صفحهٔ
  اول خوانده‌نشده‌ها را بگیرید تا با کوچک‌شدن فهرست، پیامی جا نماند.
- **`select`، `select_outbox` و `latest_outbox`** به تنظیم IP در بخش امنیتی پنل
  نیاز دارند، وگرنه خطای `ApiStatus::AccessDenied` می‌دهند.
- **حساب‌های آزمایشی** فقط به شماره‌ی صاحب حساب می‌توانند پیامک بفرستند.
- **حساب جدید باید احراز هویت شود.** تا وقتی احراز هویت کامل نشود، همه‌ی متدها
  خطای `ApiStatus::AccountNotVerified` (کد ۴۳۰) می‌دهند، حتی متدهای رایگانی
  مثل `server_time`.
- **توکن‌های lookup قاعده دارند.** هر کدام حداکثر ۱۰۰ کاراکتر است و نباید خط
  جدید یا `_` داشته باشد. `token`، `token2` و `token3` نباید فاصله داشته باشند؛
  `token10` تا ۵ و `token20` تا ۸ فاصله را قبول می‌کند. کاوه‌نگار برای این
  خطاها کد ۴۳۱ برمی‌گرداند، برای همین این کتابخانه پیش از ارسال جلویش را می‌گیرد.
- **همه‌ی شماره‌ها بررسی می‌شوند.** فقط رقم‌های انگلیسی با `+` اختیاری در ابتدا
  پذیرفته می‌شود (`09121234567`، `+989121234567`، `00989121234567`). کاوه‌نگار
  لیست گیرنده‌ها را با ویرگول جدا می‌کند، پس بدون این بررسی شماره‌ای که کاربر
  وارد کرده، مثل `"0912…,0913…"`، بی‌صدا چند گیرنده می‌شد و هزینه‌اش با شما بود.
  رقم‌های فارسی (`۰۹۱۲`) را پیش از ارسال به انگلیسی تبدیل کنید.
- **ارسال دوباره ممکن است دو بار بفرستد.** بعد از timeout شاید پیام در راه
  باشد و `is_retryable()` این را نمی‌داند. پیش از تکرار `send` حتماً `local_ids`
  بگذارید تا کاوه‌نگار تکراری را نفرستد، و برای OTP کد تازه بسازید.
- شناسه‌های محلی پیامک از نوع `i64` هستند. شناسهٔ تماس صوتی رشته است و نباید ویرگول یا نویسهٔ کنترلی داشته باشد.

## لایسنس

این پروژه تحت [لیسانس MIT](LICENSE) منتشر شده است.

این یک کتابخانه‌ی غیررسمی و متن‌باز است و وابستگی رسمی به کاوه‌نگار ندارد.

نگهدارنده: **گودرز جعفری** — [hi@goudarzjafari.com](mailto:hi@goudarzjafari.com)  
کد منبع و گزارش مشکل: <https://github.com/goudarz/kavenegar-rs>

</div>
