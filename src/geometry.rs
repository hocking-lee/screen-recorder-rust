use std::str::FromStr;
pub type Point = (i32, i32);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl FromStr for Rect {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = "需要 X,Y,W,H，宽高必须大于零";
        let v: Vec<i32> = s
            .split(',')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| err)?;
        match v.as_slice() {
            &[x, y, w, h]
                if x >= 0
                    && y >= 0
                    && w > 0
                    && h > 0
                    && x.checked_add(w).is_some()
                    && y.checked_add(h).is_some() =>
            {
                Ok(Self { x, y, w, h })
            }
            _ => Err(err),
        }
    }
}
impl Rect {
    pub fn full(w: i32, h: i32) -> Self {
        Self { x: 0, y: 0, w, h }
    }
    pub fn between((x, y): Point, (a, b): Point) -> Self {
        Self {
            x: x.min(a),
            y: y.min(b),
            w: (a - x).abs(),
            h: (b - y).abs(),
        }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn contains(self, (x, y): Point) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn clip(self, b: Self) -> Option<Self> {
        let x = self.x.max(b.x);
        let y = self.y.max(b.y);
        let w = self.right().min(b.right()) - x;
        let h = self.bottom().min(b.bottom()) - y;
        (w > 0 && h > 0).then_some(Self { x, y, w, h })
    }
    pub fn moved(self, dx: i32, dy: i32, b: Self) -> Self {
        Self {
            x: (self.x + dx).clamp(b.x, b.right() - self.w),
            y: (self.y + dy).clamp(b.y, b.bottom() - self.h),
            ..self
        }
    }
    // -1 和 1 分别表示靠近起始边与结束边，0 表示保持该轴不变。
    pub fn edges(self, (x, y): Point) -> Point {
        let edge = |v: i32, a: i32, z: i32| {
            if (v - a).abs() <= 6 {
                -1
            } else if (v - z).abs() <= 6 {
                1
            } else {
                0
            }
        };
        if x < self.x - 6 || x > self.right() + 6 || y < self.y - 6 || y > self.bottom() + 6 {
            return (0, 0);
        }
        (
            edge(x, self.x, self.right()),
            edge(y, self.y, self.bottom()),
        )
    }
    pub fn resized(self, (ex, ey): Point, dx: i32, dy: i32, b: Self) -> Self {
        let mut r = self;
        if ex < 0 {
            r.x = (r.x + dx).clamp(b.x, self.right() - 1);
            r.w = self.right() - r.x;
        }
        if ex > 0 {
            r.w = (r.w + dx).clamp(1, b.right() - r.x);
        }
        if ey < 0 {
            r.y = (r.y + dy).clamp(b.y, self.bottom() - 1);
            r.h = self.bottom() - r.y;
        }
        if ey > 0 {
            r.h = (r.h + dy).clamp(1, b.bottom() - r.y);
        }
        r
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds() {
        let b = Rect::full(80, 50);
        let r = Rect::between((60, 40), (20, 20));
        assert_eq!(r.moved(90, -50, b), "40,0,40,20".parse().unwrap());
        assert_eq!(
            r.resized((-1, 1), -90, 80, b),
            "0,20,60,30".parse().unwrap()
        );
        assert_eq!(r.resized((1, -1), -80, 80, b), "20,39,1,1".parse().unwrap());
        assert_eq!(
            r.clip(Rect::full(30, 25)),
            Some("20,20,10,5".parse().unwrap())
        );
    }
    #[test]
    fn bad_area() {
        for s in ["1,2,0,4", "-1,0,1,1", "1,2,3", "1,0,2147483647,2"] {
            assert!(s.parse::<Rect>().is_err());
        }
    }
}
