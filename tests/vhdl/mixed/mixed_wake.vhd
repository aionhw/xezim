library ieee;
use ieee.std_logic_1164.all;
entity direct_gate is
  port (a,b : in std_logic_vector(3 downto 0);
        y : out std_logic_vector(3 downto 0));
end;
architecture rtl of direct_gate is
  signal tmp : std_logic_vector(3 downto 0);
begin
  tmp <= a xor b;
  y <= tmp;
end;
library ieee;
use ieee.std_logic_1164.all;
entity timed_gate is
  port (d : in std_logic_vector(3 downto 0);
        q : out std_logic_vector(3 downto 0));
end;
architecture rtl of timed_gate is
begin
  q <= transport d after 3 ns;
end;
